use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, DATE, HeaderMap, HeaderValue};
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use sha1::Sha1;
use uuid::Uuid;

use super::{LoginError, REQUEST_TIMEOUT, SESSION_EXPIRED, ZhihuClient, endpoint, excerpt, send};
use crate::display::{object, python_text, require_object, truthy};

mod dimensions;

const MAX_IMAGE_POLLS: usize = 15;
const IMAGE_POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(crate) struct ImageInfo {
    src: Value,
    original_src: Value,
    watermark: Value,
    watermark_src: Value,
    width: u32,
    height: u32,
}

impl ImageInfo {
    fn html(&self) -> String {
        let Self {
            src,
            original_src,
            watermark,
            watermark_src,
            width,
            height,
        } = self;
        let src = python_text(src);
        let original_src = python_text(original_src);
        let watermark = python_text(watermark);
        let watermark_src = python_text(watermark_src);
        format!(
            "<img src=\"{src}\" data-caption=\"\" data-size=\"normal\" \
             data-rawwidth=\"{width}\" data-rawheight=\"{height}\" \
             data-watermark=\"{watermark}\" data-original-src=\"{original_src}\" \
             data-watermark-src=\"{watermark_src}\" data-private-watermark-src=\"\"/>"
        )
    }

    fn media(&self) -> Value {
        json!({"image": {
            "width": self.width,
            "height": self.height,
            "url": self.src,
            "originalUrl": self.original_src,
            "watermark": self.watermark,
            "watermarkUrl": self.watermark_src
        }})
    }
}

impl ZhihuClient {
    pub(crate) fn upload_image(&self, path: &Path, source: &str) -> Result<ImageInfo> {
        if !path.is_file() {
            bail!("Image file not found: {}", path.display());
        }
        let bytes = fs::read(path).with_context(|| format!("Read image {}", path.display()))?;
        let digest = format!("{:x}", md5::compute(&bytes));
        let request = self.session.post(self.urls.images.clone()).json(&json!({
            "image_hash": digest,
            "source": source
        }));
        let result: Value = expect_status(
            send(request, "Image registration failed")?,
            "Image registration failed",
            &[StatusCode::OK],
        )?
        .json()
        .context("Invalid image registration response")?;

        let upload = required_field(&result, "upload_file")?;
        let image_id = python_text(required_field(upload, "image_id")?);
        let state = required_field(upload, "state")?;
        if state.as_f64() == Some(2.0) {
            let key = python_text(required_field(upload, "object_key")?);
            self.upload_to_oss(&key, required_field(&result, "upload_token")?, bytes)?;
        } else if state.as_f64() != Some(1.0) && state != true {
            bail!("Unexpected image state: {}", python_text(state));
        }

        let data = self.poll_image(&image_id)?;
        let (width, height) = dimensions::read(path).unwrap_or_default();
        Ok(ImageInfo {
            src: required_field(&data, "src")?.clone(),
            original_src: required_field(&data, "original_src")?.clone(),
            watermark: data
                .get("watermark")
                .cloned()
                .unwrap_or_else(|| json!("watermark")),
            watermark_src: data
                .get("watermark_src")
                .cloned()
                .unwrap_or_else(|| json!("")),
            width,
            height,
        })
    }

    fn upload_to_oss(&self, key: &str, token: &Value, bytes: Vec<u8>) -> Result<()> {
        let date = httpdate::fmt_http_date(SystemTime::now());
        let headers = oss_headers(key, token, &date)?;
        let segments: Vec<&str> = key.split('/').collect();
        let url = endpoint(&self.urls.oss, &segments)?;
        // The upload only uses the temporary OSS credentials returned for this object.
        let client = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .https_only(true)
            .redirect(Policy::none())
            .build()?;
        let request = client.put(url).headers(headers).body(bytes);
        expect_status(
            send(request, "OSS upload failed")?,
            "OSS upload failed",
            &[StatusCode::OK],
        )?;
        Ok(())
    }

    fn poll_image(&self, image_id: &str) -> Result<Value> {
        let url = endpoint(&self.urls.images, &[image_id])?;
        for _ in 0..MAX_IMAGE_POLLS {
            let response = send(self.session.get(url.clone()), "Image poll failed")?;
            let data: Value = expect_status(response, "Image poll failed", &[StatusCode::OK])?
                .json()
                .context("Invalid image status response")?;
            require_object(&data)?;
            if data["status"] == "success" {
                return Ok(data);
            }
            thread::sleep(IMAGE_POLL_INTERVAL);
        }
        bail!("Image processing timed out")
    }

    fn create_content_draft(&self, action: &str) -> Result<String> {
        let url = endpoint(&self.urls.v4, &["content", "drafts"])?;
        let request = self.session.post(url).json(&json!({"action": action}));
        let response = send_authenticated(request, "Create draft failed", &[StatusCode::OK])?;
        let data: Value = response.json().context("Invalid draft response")?;
        require_object(&data)?;
        if let Some(payload) = data.get("data") {
            require_object(payload)?;
        }
        identifier(&data["data"]["content_id"]).context("Draft created but no content_id returned")
    }

    fn publish_content(&self, payload: &Value) -> Result<Value> {
        let url = endpoint(&self.urls.v4, &["content", "publish"])?;
        let request = self
            .session
            .post(url)
            .header("x-requested-with", "fetch")
            .json(payload);
        let response = send_authenticated(
            request,
            "Publish failed",
            &[StatusCode::OK, StatusCode::CREATED],
        )?;
        let data = object(response.json().unwrap_or_else(|_| json!({})))?;
        let code = &data["code"];
        if !code.is_null() && code.as_f64() != Some(0.0) && code.as_bool() != Some(false) {
            let message = ["message", "toast_message"]
                .iter()
                .find_map(|key| data.get(*key).filter(|message| truthy(message)))
                .map_or_else(|| "Unknown error".to_owned(), python_text);
            bail!("Publish failed: {message}");
        }
        if let Some(payload) = data.get("data") {
            require_object(payload)?;
        }
        Ok(data["data"]["result"]
            .as_str()
            .and_then(|result| serde_json::from_str(result).ok())
            .unwrap_or(data))
    }

    pub(crate) fn create_question(
        &self,
        title: &str,
        detail: &str,
        topics: &[String],
        images: &[ImageInfo],
    ) -> Result<Value> {
        if !images.is_empty() {
            return self.publish_content(&json!({
                "action": "question",
                "data": {
                    "title": {"title": title},
                    "topic": {"topics": topics},
                    "hybrid": hybrid(detail, images, detail.chars().count()),
                    "extra_info": {"publisher": "pc"},
                    "questionConfig": {"type": "0"},
                    "draft": {"disabled": 1}
                }
            }));
        }

        let url = endpoint(&self.urls.v4, &["questions"])?;
        let mut payload = json!({"title": title, "detail": detail});
        if !topics.is_empty() {
            payload["topic_url_tokens"] = json!(topics);
        }
        let request = self.session.post(url).json(&payload);
        let response = send_authenticated(
            request,
            "Create question failed",
            &[StatusCode::OK, StatusCode::CREATED],
        )?;
        Ok(response.json().unwrap_or_else(|_| json!({})))
    }

    pub(crate) fn create_pin(
        &self,
        title: &str,
        content: &str,
        images: &[ImageInfo],
    ) -> Result<Value> {
        let draft_id = self.create_content_draft("pin")?;
        let milliseconds = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let mut payload = json!({
            "action": "pin",
            "data": {
                "publish": {"traceId": format!("{milliseconds},{}", Uuid::new_v4())},
                "commentsPermission": {"comment_permission": "all"},
                "extra_info": {"view_permission": "all", "publisher": "pc"},
                "draft": {"disabled": 1, "id": draft_id},
                "title": {"title": title},
            }
        });
        let data = &mut payload["data"];
        if images.is_empty() {
            let content = content.trim();
            let html = if content.is_empty() {
                String::new()
            } else {
                format!("<p>{content}</p>")
            };
            data["hybrid"] = json!({"html": html, "textLength": content.chars().count()});
        } else {
            let medias: Vec<Value> = images.iter().map(ImageInfo::media).collect();
            data["hybrid"] = hybrid(
                content,
                images,
                title.chars().count() + content.chars().count(),
            );
            data["media"] = json!({"medias": medias});
        }
        self.publish_content(&payload)
    }

    pub(crate) fn create_article(
        &self,
        title: &str,
        content: &str,
        topics: &[String],
        images: &[ImageInfo],
    ) -> Result<Value> {
        if !images.is_empty() {
            let draft_id = self.create_content_draft("article")?;
            return self.publish_content(&json!({
                "action": "article",
                "data": {
                    "title": {"title": title},
                    "hybrid": hybrid(content, images, content.chars().count()),
                    "extra_info": {"publisher": "pc"},
                    "draft": {"disabled": 1, "id": draft_id},
                    "commentsPermission": {"comment_permission": "anyone"}
                }
            }));
        }

        let base = &self.urls.zhuanlan;
        let url = endpoint(base, &["articles", "drafts"])?;
        let request = self.session.post(url).json(&json!({}));
        let response =
            send_authenticated(request, "Create article draft failed", &[StatusCode::OK])?;
        let draft: Value = response.json().context("Invalid draft response")?;
        require_object(&draft)?;
        let draft_id = identifier(&draft["id"]).context("Draft created but no ID returned")?;

        let mut update = json!({"title": title, "content": content});
        if !topics.is_empty() {
            update["topics"] = json!(topics);
        }
        let url = endpoint(base, &["articles", &draft_id, "draft"])?;
        let response = send(
            self.session.patch(url).json(&update),
            "Update article draft failed",
        )?;
        expect_status(
            response,
            "Update article draft failed",
            &[StatusCode::OK, StatusCode::NO_CONTENT],
        )?;

        let url = endpoint(base, &["articles", &draft_id, "publish"])?;
        let request = self
            .session
            .put(url)
            .json(&json!({"column": null, "commentPermission": "anyone"}));
        let response = send_authenticated(request, "Publish article failed", &[StatusCode::OK])?;
        Ok(response.json().unwrap_or_else(|_| json!({})))
    }
}

fn hybrid(content: &str, images: &[ImageInfo], text_length: usize) -> Value {
    let mut html = content.to_owned();
    for image in images {
        html.push_str(&image.html());
    }
    json!({"html": html, "textLength": text_length})
}

fn expect_status(response: Response, action: &str, accepted: &[StatusCode]) -> Result<Response> {
    let status = response.status();
    if !accepted.contains(&status) {
        bail!("{action} ({}): {}", status.as_u16(), excerpt(response));
    }
    Ok(response)
}

fn send_authenticated(
    request: RequestBuilder,
    action: &str,
    accepted: &[StatusCode],
) -> Result<Response> {
    let response = send(request, action)?;
    if response.status() == StatusCode::UNAUTHORIZED {
        return Err(LoginError(SESSION_EXPIRED).into());
    }
    expect_status(response, action, accepted)
}

fn required_text<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    required_field(data, key)?
        .as_str()
        .with_context(|| format!("Missing or invalid {key}"))
}

fn required_field<'a>(data: &'a Value, key: &str) -> Result<&'a Value> {
    require_object(data)?;
    data.get(key).with_context(|| format!("'{key}'"))
}

fn identifier(value: &Value) -> Option<String> {
    truthy(value).then(|| python_text(value))
}

fn oss_headers(key: &str, token: &Value, date: &str) -> Result<HeaderMap> {
    let content_type = "image/jpeg";
    let access_id = required_text(token, "access_id")?;
    let access_key = required_text(token, "access_key")?;
    let security_token = required_text(token, "access_token")?;
    let to_sign = format!(
        "PUT\n\n{content_type}\n{date}\nx-oss-security-token:{security_token}\n/zhihu-pics/{key}"
    );
    let mut signer =
        Hmac::<Sha1>::new_from_slice(access_key.as_bytes()).context("Invalid OSS key")?;
    signer.update(to_sign.as_bytes());
    let signature = STANDARD.encode(signer.finalize().into_bytes());

    let mut authorization = HeaderValue::from_str(&format!("OSS {access_id}:{signature}"))?;
    authorization.set_sensitive(true);
    let mut security_token = HeaderValue::from_str(security_token)?;
    security_token.set_sensitive(true);
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(DATE, HeaderValue::from_str(date)?);
    headers.insert(AUTHORIZATION, authorization);
    headers.insert("x-oss-security-token", security_token);
    Ok(headers)
}

#[cfg(test)]
mod tests {
    use super::{AUTHORIZATION, ImageInfo, Uuid, Value, json, oss_headers};
    use crate::client::tests::mock_client;

    #[test]
    fn text_article_creates_updates_and_publishes_one_draft() {
        let (client, server) = mock_client(vec![
            (200, json!({"id": "draft-42"})),
            (204, Value::Null),
            (200, json!({"id": 42})),
        ]);
        let result = client
            .create_article("标题", "<p>内容</p>", &["topic-5".into()], &[])
            .expect("publish article fixture");
        assert_eq!(result, json!({"id": 42}));
        let requests = server.join().expect("fixture finished");
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].target, "/api/articles/drafts");
        assert_eq!(requests[0].body, json!({}));
        assert_eq!(requests[1].method, "PATCH");
        assert_eq!(requests[1].target, "/api/articles/draft-42/draft");
        assert_eq!(
            requests[1].body,
            json!({"title": "标题", "content": "<p>内容</p>", "topics": ["topic-5"]})
        );
        assert_eq!(requests[2].method, "PUT");
        assert_eq!(requests[2].target, "/api/articles/draft-42/publish");
        assert_eq!(
            requests[2].body,
            json!({"column": null, "commentPermission": "anyone"})
        );
    }

    #[test]
    fn pin_with_images_preserves_media_and_counts_unicode_characters() {
        let (client, server) = mock_client(vec![
            (200, json!({"data": {"content_id": "draft-42"}})),
            (201, json!({"code": 0, "data": {"result": "{\"id\":42}"}})),
        ]);
        let image = ImageInfo {
            src: "https://pic-private.zhihu.com/example.jpg".into(),
            original_src: "https://pic-private.zhihu.com/original.jpg".into(),
            watermark: json!("watermark"),
            watermark_src: json!(""),
            width: 5,
            height: 10,
        };
        assert_eq!(
            client
                .create_pin("标题 🛠", "内容", &[image])
                .expect("publish pin fixture"),
            json!({"id": 42})
        );
        let requests = server.join().expect("fixture finished");
        assert_eq!(requests[0].target, "/api/v4/content/drafts");
        assert_eq!(requests[0].body, json!({"action": "pin"}));
        assert_eq!(requests[1].target, "/api/v4/content/publish");
        let data = &requests[1].body["data"];
        assert_eq!(data["draft"]["id"], "draft-42");
        assert_eq!(data["hybrid"]["textLength"], 6);
        let html = data["hybrid"]["html"].as_str().expect("article HTML");
        assert!(html.starts_with("内容<img src=\"https://pic-private.zhihu.com/example.jpg\" "));
        assert!(html.contains("data-rawwidth=\"5\" data-rawheight=\"10\""));
        assert_eq!(data["media"]["medias"][0]["image"]["width"], 5);
        let trace = data["publish"]["traceId"].as_str().expect("trace ID");
        let (timestamp, uuid) = trace.split_once(',').expect("timestamp and UUID");
        assert!(timestamp.parse::<u128>().is_ok());
        assert!(Uuid::parse_str(uuid).is_ok());
    }

    #[test]
    fn registered_image_is_polled_and_dimensions_come_from_file_bytes() {
        let mut file = tempfile::NamedTempFile::new().expect("temporary image fixture");
        image::DynamicImage::new_rgb8(2, 3)
            .write_to(file.as_file_mut(), image::ImageFormat::Pnm)
            .expect("write PNM fixture");
        let (client, server) = mock_client(vec![
            (200, json!({"upload_file": {"image_id": 123, "state": 1.0}})),
            (
                200,
                json!({"status": "success", "src": "https://pic-private.zhihu.com/img.jpg", "original_src": "https://pic-private.zhihu.com/src.jpg"}),
            ),
        ]);
        let info = client
            .upload_image(file.path(), "article")
            .expect("already-registered image");
        assert_eq!((info.width, info.height), (2, 3));
        assert_eq!(info.watermark, "watermark");
        let requests = server.join().expect("fixture finished");
        assert_eq!(requests[0].target, "/images");
        assert_eq!(requests[0].body["source"], "article");
        let bytes = std::fs::read(file.path()).expect("fixture image bytes");
        assert_eq!(
            requests[0].body["image_hash"],
            format!("{:x}", md5::compute(bytes))
        );
        assert_eq!(requests[1].target, "/images/123");
    }

    #[test]
    fn oss_header_signature_matches_reference_vector() {
        let headers = oss_headers(
            "v2-image",
            &json!({"access_id": "test-id", "access_key": "test-key", "access_token": "test-token"}),
            "Thu, 01 Jan 1970 00:00:00 GMT",
        ).expect("OSS signing headers");
        assert_eq!(
            headers[AUTHORIZATION],
            "OSS test-id:b/YnvkB3y4UQrsQbKYzpbCE1ybc="
        );
        assert!(headers[AUTHORIZATION].is_sensitive());
        assert!(headers["x-oss-security-token"].is_sensitive());
    }
}
