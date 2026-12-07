use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::blocking::{Client, ClientBuilder, RequestBuilder, Response};
use reqwest::cookie::Jar;
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, HeaderMap, HeaderValue, REFERER, USER_AGENT};
use reqwest::redirect::Policy;
use reqwest::{Method, StatusCode, Url};
use serde_json::{Value, json};

use crate::auth::Cookies;

mod publish;

#[cfg(test)]
mod tests;

pub(crate) use publish::ImageInfo;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const CHROME_VERSION: &str = "145";
const BASE_URL: &str = "https://www.zhihu.com/";
const SESSION_EXPIRED: &str = "Session expired or not logged in";
const ACCESS_DENIED: &str = "Access denied — check login status";

#[derive(Debug)]
struct LoginError(&'static str);

impl fmt::Display for LoginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for LoginError {}

pub(crate) fn browser_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    let agent = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
         (KHTML, like Gecko) Chrome/{CHROME_VERSION}.0.0.0 Safari/537.36"
    );
    let brands = format!(
        "\"Not:A-Brand\";v=\"99\", \"Google Chrome\";v=\"{CHROME_VERSION}\", \
         \"Chromium\";v=\"{CHROME_VERSION}\""
    );
    headers.insert(
        USER_AGENT,
        HeaderValue::from_str(&agent).expect("user agent is ASCII"),
    );
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json, text/plain, */*"),
    );
    headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
    headers.insert(REFERER, HeaderValue::from_static(BASE_URL));
    headers.insert(
        "sec-ch-ua",
        HeaderValue::from_str(&brands).expect("client hints are ASCII"),
    );
    headers.insert("sec-ch-ua-mobile", HeaderValue::from_static("?0"));
    headers.insert(
        "sec-ch-ua-platform",
        HeaderValue::from_static("\"Windows\""),
    );
    headers
}

pub(crate) fn cookie_jar(cookies: &Cookies) -> Result<Arc<Jar>> {
    let base = Url::parse(BASE_URL)?;
    let jar = Arc::new(Jar::default());
    for (name, value) in cookies {
        jar.add_cookie_str(
            &format!("{name}={value}; Domain=.zhihu.com; Path=/; Secure"),
            &base,
        );
    }
    Ok(jar)
}

pub(crate) fn http_builder(headers: HeaderMap) -> ClientBuilder {
    Client::builder()
        .default_headers(headers)
        .https_only(true)
        .timeout(REQUEST_TIMEOUT)
        .redirect(Policy::custom(|attempt| {
            let url = attempt.url();
            let zhihu_host = url
                .host_str()
                .is_some_and(|host| host == "zhihu.com" || host.ends_with(".zhihu.com"));
            if url.scheme() != "https" || !zhihu_host {
                attempt.stop()
            } else if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        }))
}

#[derive(Debug)]
struct Endpoints {
    v4: Url,
    v3: Url,
    zhuanlan: Url,
    images: Url,
    oss: Url,
}

impl Endpoints {
    fn zhihu() -> Result<Self> {
        Ok(Self {
            v4: Url::parse("https://www.zhihu.com/api/v4")?,
            v3: Url::parse("https://www.zhihu.com/api/v3")?,
            zhuanlan: Url::parse("https://zhuanlan.zhihu.com/api")?,
            images: Url::parse("https://api.zhihu.com/images")?,
            oss: Url::parse("https://zhihu-pics-upload.zhimg.com/")?,
        })
    }
}

#[derive(Debug)]
pub(crate) struct ZhihuClient {
    session: Client,
    urls: Endpoints,
}

impl ZhihuClient {
    pub(crate) fn new(cookies: &Cookies) -> Result<Self> {
        let mut headers = browser_headers();
        if let Some(xsrf) = cookies.get("_xsrf").filter(|value| !value.is_empty()) {
            let mut value = HeaderValue::from_str(xsrf).context("Invalid CSRF cookie")?;
            value.set_sensitive(true);
            headers.insert("x-xsrftoken", value);
        }
        Ok(Self {
            session: http_builder(headers)
                .cookie_provider(cookie_jar(cookies)?)
                .build()?,
            urls: Endpoints::zhihu()?,
        })
    }

    fn get(&self, url: Url, query: &[(&str, &str)]) -> Result<Value> {
        let response = send(self.session.get(url).query(query), "Request failed")?;
        match response.status() {
            StatusCode::UNAUTHORIZED => Err(LoginError(SESSION_EXPIRED).into()),
            StatusCode::FORBIDDEN => Err(LoginError(ACCESS_DENIED).into()),
            StatusCode::OK => response.json().context("Invalid JSON response"),
            status => bail!(
                "API request failed with status {}: {}",
                status.as_u16(),
                excerpt(response)
            ),
        }
    }

    pub(crate) fn get_self_info(&self) -> Result<Value> {
        let result = self.get(endpoint(&self.urls.v4, &["me"])?, &[])?;
        Ok(if result.is_object() {
            result
        } else {
            json!({})
        })
    }

    pub(crate) fn search(
        &self,
        keyword: &str,
        search_type: &str,
        offset: i64,
        limit: i64,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["search_v3"])?,
            &[
                ("gk_version", "gz-gaokao"),
                ("t", search_type),
                ("q", keyword),
                ("correction", "1"),
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
                ("filter_fields", "lc_idx"),
                ("lc_idx", "0"),
                ("show_all_topics", "0"),
                ("search_source", "Normal"),
            ],
        )
    }

    pub(crate) fn get_hot_list(&self, limit: i64) -> Result<Value> {
        let limit = limit.to_string();
        let result = self.get(
            endpoint(&self.urls.v4, &["creators", "rank", "hot"])?,
            &[("domain", "0"), ("limit", &limit)],
        );
        match result {
            Err(error) if error.downcast_ref::<LoginError>().is_none() => {
                let fallback =
                    endpoint(&self.urls.v3, &["feed", "topstory", "hot-lists", "total"])?;
                self.get(fallback, &[("limit", &limit)]).map(data_list)
            }
            other => other.map(data_list),
        }
    }

    pub(crate) fn get_question(&self, question_id: &str) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["questions", question_id])?,
            &[(
                "include",
                concat!(
                    "data[*].author,answer_count,follower_count,visit_count,comment_count,",
                    "created_time,updated_time,detail,topics"
                ),
            )],
        )
    }

    pub(crate) fn get_question_answers(
        &self,
        question_id: &str,
        offset: i64,
        limit: i64,
        sort_by: &str,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["questions", question_id, "answers"])?,
            &[
                (
                    "include",
                    "data[*].content,voteup_count,comment_count,created_time,updated_time,author",
                ),
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
                ("sort_by", sort_by),
            ],
        )
    }

    pub(crate) fn get_answer(&self, answer_id: &str) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["answers", answer_id])?,
            &[(
                "include",
                "content,voteup_count,comment_count,created_time,updated_time,author,question",
            )],
        )
    }

    pub(crate) fn get_user_profile(&self, url_token: &str) -> Result<Value> {
        self.get(endpoint(&self.urls.v4, &["members", url_token])?, &[("include", concat!(
            "answer_count,articles_count,follower_count,following_count,voteup_count,thanked_count,",
            "favorite_count,favorited_count,gender,badge,description,business,educations,employments,locations"
        ))])
    }

    pub(crate) fn get_user_answers(
        &self,
        url_token: &str,
        offset: i64,
        limit: i64,
        sort_by: &str,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["members", url_token, "answers"])?,
            &[
                (
                    "include",
                    "data[*].content,voteup_count,comment_count,created_time,question",
                ),
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
                ("sort_by", sort_by),
            ],
        )
    }

    pub(crate) fn get_user_articles(
        &self,
        url_token: &str,
        offset: i64,
        limit: i64,
        sort_by: &str,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["members", url_token, "articles"])?,
            &[
                (
                    "include",
                    "data[*].content,voteup_count,comment_count,created_time,updated_time",
                ),
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
                ("sort_by", sort_by),
            ],
        )
    }

    pub(crate) fn get_followers(&self, url_token: &str, offset: i64, limit: i64) -> Result<Value> {
        self.get_member_relation(url_token, "followers", offset, limit)
    }

    pub(crate) fn get_following(&self, url_token: &str, offset: i64, limit: i64) -> Result<Value> {
        self.get_member_relation(url_token, "followees", offset, limit)
    }

    fn get_member_relation(
        &self,
        url_token: &str,
        relation: &str,
        offset: i64,
        limit: i64,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["members", url_token, relation])?,
            &[
                (
                    "include",
                    "data[*].answer_count,articles_count,follower_count",
                ),
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
            ],
        )
    }

    pub(crate) fn get_feed(&self, limit: i64) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v3, &["feed", "topstory", "recommend"])?,
            &[
                ("page_number", "1"),
                ("limit", &limit.to_string()),
                ("action", "down"),
            ],
        )
        .map(data_list)
    }

    pub(crate) fn get_topic(&self, topic_id: &str) -> Result<Value> {
        self.get(endpoint(&self.urls.v4, &["topics", topic_id])?, &[])
    }

    pub(crate) fn get_topic_hot_questions(
        &self,
        topic_id: &str,
        offset: i64,
        limit: i64,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["topics", topic_id, "feeds", "essence"])?,
            &[
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
            ],
        )
    }

    pub(crate) fn get_answer_comments(
        &self,
        answer_id: &str,
        offset: i64,
        limit: i64,
        order: &str,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["answers", answer_id, "comments"])?,
            &[
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
                ("order", order),
                ("status", "open"),
            ],
        )
    }

    pub(crate) fn get_collections(&self, offset: i64, limit: i64) -> Result<Value> {
        let me = self.get_self_info()?;
        let url_token = me["url_token"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or(LoginError(
                "Cannot retrieve user info — confirm login status",
            ))?;
        self.get(
            endpoint(&self.urls.v4, &["members", url_token, "favlists"])?,
            &[
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
            ],
        )
    }

    pub(crate) fn get_notifications(
        &self,
        limit: i64,
        offset: i64,
        entry_name: &str,
    ) -> Result<Value> {
        self.get(
            endpoint(&self.urls.v4, &["notifications", "v2", "recent"])?,
            &[
                ("limit", &limit.to_string()),
                ("entry_name", entry_name),
                ("offset", &offset.to_string()),
            ],
        )
    }

    pub(crate) fn vote_up(&self, answer_id: &str) -> bool {
        self.vote(answer_id, "up", "Vote up failed")
    }

    pub(crate) fn vote_neutral(&self, answer_id: &str) -> bool {
        self.vote(answer_id, "neutral", "Vote cancel failed")
    }

    fn vote(&self, answer_id: &str, vote: &str, action: &str) -> bool {
        let request = endpoint(&self.urls.v4, &["answers", answer_id, "voters"])
            .map(|url| self.session.post(url).json(&json!({"type": vote})));
        request_succeeded(request, action, &[StatusCode::OK])
    }

    pub(crate) fn follow_question(&self, question_id: &str) -> bool {
        self.set_follow(question_id, Method::POST, "Follow question failed")
    }

    pub(crate) fn unfollow_question(&self, question_id: &str) -> bool {
        self.set_follow(question_id, Method::DELETE, "Unfollow question failed")
    }

    fn set_follow(&self, question_id: &str, method: Method, action: &str) -> bool {
        let request = endpoint(&self.urls.v4, &["questions", question_id, "followers"])
            .map(|url| self.session.request(method, url));
        request_succeeded(request, action, &[StatusCode::OK, StatusCode::NO_CONTENT])
    }

    pub(crate) fn delete_question(&self, question_id: &str) -> Result<bool> {
        self.delete_owned(
            endpoint(&self.urls.v4, &["questions", question_id])?,
            "question",
        )
    }

    pub(crate) fn delete_pin(&self, pin_id: &str) -> Result<bool> {
        self.delete_owned(endpoint(&self.urls.v4, &["pins", pin_id])?, "pin")
    }

    pub(crate) fn delete_article(&self, article_id: &str) -> Result<bool> {
        self.delete_owned(
            endpoint(&self.urls.zhuanlan, &["articles", article_id])?,
            "article",
        )
    }

    fn delete_owned(&self, url: Url, kind: &str) -> Result<bool> {
        let response = send(self.session.delete(url), &format!("Delete {kind} failed"))?;
        match response.status() {
            StatusCode::UNAUTHORIZED => Err(LoginError(SESSION_EXPIRED).into()),
            StatusCode::FORBIDDEN => bail!("No permission to delete this {kind}"),
            status => Ok(matches!(status, StatusCode::OK | StatusCode::NO_CONTENT)),
        }
    }
}

fn endpoint(base: &Url, segments: &[&str]) -> Result<Url> {
    if segments
        .iter()
        .any(|segment| matches!(*segment, "." | ".."))
    {
        bail!("Invalid resource identifier");
    }
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|()| anyhow::anyhow!("Invalid API base URL"))?
        .extend(segments);
    Ok(url)
}

fn data_list(value: Value) -> Value {
    match value {
        Value::Object(_) => value,
        Value::Array(_) => json!({"data": value}),
        _ => json!({"data": []}),
    }
}

fn send(request: RequestBuilder, action: &str) -> Result<Response> {
    request
        .send()
        .map_err(|error| anyhow::anyhow!("{action}: {}", error.without_url()))
}

fn request_succeeded(
    request: Result<RequestBuilder>,
    action: &str,
    accepted: &[StatusCode],
) -> bool {
    match request.and_then(|request| send(request, action)) {
        Ok(response) => accepted.contains(&response.status()),
        Err(error) => {
            log::error!("{error}");
            false
        }
    }
}

fn excerpt(response: Response) -> String {
    response
        .text()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect()
}
