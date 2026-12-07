use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageFormat, Luma};
use qrcode::QrCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::cookie::Jar;
use reqwest::header::{ACCEPT, HeaderName, HeaderValue, ORIGIN, REFERER};
use reqwest::{StatusCode, Url};
use serde_json::{Value, json};

use super::{
    Cookies, HOME_URL, cookies_for_url, has_required_cookies, parse_cookies, private_tempfile,
};
use crate::client::{browser_headers, http_builder};
use crate::display;

const ORIGIN_URL: &str = "https://www.zhihu.com";
const SIGN_IN_URL: &str = "https://www.zhihu.com/signin";
const DEVICE_URL: &str = "https://www.zhihu.com/udid";
const CAPTCHA_URL: &str = "https://www.zhihu.com/api/v3/oauth/captcha/v2?type=captcha_sign_in";
const QRCODE_URL: &str = "https://www.zhihu.com/api/v3/account/api/login/qrcode";
const ME_URL: &str = "https://www.zhihu.com/api/v4/me";
const PNG_FILE: &str = "login_qrcode.png";
const INITIAL_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_TIMEOUT: Duration = Duration::from_secs(120);
const POLL_INTERVAL: Duration = Duration::from_millis(150);

struct LoginSession {
    client: Client,
    jar: Arc<Jar>,
    home: Url,
    me: Url,
}

impl LoginSession {
    fn new() -> Result<Self> {
        let jar = Arc::new(Jar::default());
        let mut headers = browser_headers();
        headers.insert(REFERER, HeaderValue::from_static(SIGN_IN_URL));
        headers.insert(ORIGIN, HeaderValue::from_static(ORIGIN_URL));
        headers.insert("x-requested-with", HeaderValue::from_static("fetch"));
        let client = http_builder(headers).cookie_provider(jar.clone()).build()?;
        Ok(Self {
            client,
            jar,
            home: Url::parse(HOME_URL)?,
            me: Url::parse(ME_URL)?,
        })
    }

    fn with_xsrf(&self, request: RequestBuilder, url: &Url) -> RequestBuilder {
        let cookies = cookies_for_url(&self.jar, url);
        if let Some(mut value) = cookies
            .get("_xsrf")
            .filter(|value| !value.is_empty())
            .and_then(|value| HeaderValue::from_str(value).ok())
        {
            value.set_sensitive(true);
            request.header("x-xsrftoken", value)
        } else {
            request
        }
    }

    fn cookies(&self, current: &Url) -> Cookies {
        let mut cookies = cookies_for_url(&self.jar, &self.home);
        cookies.extend(cookies_for_url(&self.jar, &self.me));
        cookies.extend(cookies_for_url(&self.jar, current));
        cookies
    }

    fn apply_scan_cookies(&self, info: &Value) {
        for (name, value) in scan_cookies(info) {
            self.jar.add_cookie_str(
                &format!("{name}={value}; Domain=zhihu.com; Path=/; Secure"),
                &self.home,
            );
        }
    }

    fn scan_request(&self, url: &Url) -> RequestBuilder {
        let request = self
            .client
            .get(url.clone())
            .timeout(INITIAL_TIMEOUT)
            .header(REFERER, "https://www.zhihu.com/signin?next=%2F")
            .header(ACCEPT, "*/*")
            .header("sec-fetch-dest", "empty")
            .header("sec-fetch-mode", "cors")
            .header("sec-fetch-site", "same-origin")
            .header("x-zse-93", "101_3_3.0");
        self.with_xsrf(request, url)
    }

    fn poll(&self, scan_url: &Url, timeout: Duration) -> Result<Cookies> {
        let expiry = Instant::now() + timeout;
        if !cookie_present(&cookies_for_url(&self.jar, scan_url), "_xsrf") {
            let _ = self.client.get(SIGN_IN_URL).timeout(INITIAL_TIMEOUT).send();
        }

        while Instant::now() < expiry {
            thread::sleep(POLL_INTERVAL);
            let Ok(response) = self.scan_request(scan_url).send() else {
                continue;
            };
            if !matches!(response.status(), StatusCode::OK | StatusCode::CREATED) {
                continue;
            }

            let info = display::object(response.json().unwrap_or_else(|_| json!({})))?;
            if scan_confirmed(&info)? || cookie_present(&self.cookies(scan_url), "z_c0") {
                break;
            }

            self.apply_scan_cookies(&info);
            if cookie_present(&self.cookies(scan_url), "z_c0") {
                break;
            }
        }

        let mut cookies = self.cookies(scan_url);
        if !cookie_present(&cookies, "z_c0") {
            let _ = self.scan_request(&self.me).send();
            cookies = self.cookies(scan_url);
        }
        if !has_required_cookies(&cookies) {
            bail!("二维码登录超时或未完成确认（未获取到 z_c0）");
        }
        Ok(cookies)
    }
}

fn cookie_present(cookies: &Cookies, name: &str) -> bool {
    cookies.get(name).is_some_and(|value| !value.is_empty())
}

fn scan_cookies(info: &Value) -> Cookies {
    let cookie = if display::truthy(&info["cookie"]) {
        &info["cookie"]
    } else {
        &info["cookies"]
    };
    let mut cookies = cookie
        .as_str()
        .filter(|value| value.contains("z_c0"))
        .map(parse_cookies)
        .unwrap_or_default();
    if display::truthy(&info["z_c0"]) {
        cookies.insert("z_c0".to_owned(), display::python_text(&info["z_c0"]));
    }
    const COOKIE_ATTRIBUTES: &[&str] = &[
        "domain",
        "path",
        "expires",
        "max-age",
        "samesite",
        "secure",
        "httponly",
        "priority",
        "partitioned",
    ];
    cookies.retain(|name, value| {
        !name.is_empty()
            && HeaderName::from_bytes(name.as_bytes()).is_ok()
            && HeaderValue::from_str(value).is_ok()
            && !COOKIE_ATTRIBUTES
                .iter()
                .any(|attribute| name.eq_ignore_ascii_case(attribute))
    });
    cookies
}

fn scan_confirmed(info: &Value) -> Result<bool> {
    let status = &info["status"];
    if status.is_boolean() || matches!(status.as_f64(), Some(0.0 | 1.0)) {
        return Ok(false);
    }
    if display::truthy(&info["access_token"]) || !info["user_id"].is_null() {
        return Ok(true);
    }
    let login_status = &info["login_status"];
    let status = if display::truthy(login_status) {
        login_status
            .as_str()
            .with_context(|| {
                format!(
                    "'{}' object has no attribute 'strip'",
                    display::type_name(login_status)
                )
            })?
            .trim()
            .to_uppercase()
    } else {
        String::new()
    };
    Ok(matches!(
        status.as_str(),
        "CONFIRMED" | "LOGIN_SUCCESS" | "SUCCESS" | "OK" | "LOGGED_IN"
    ) || info["success"] == true
        || info["logged_in"] == true)
}

pub(super) fn login(directory: &Path) -> Result<Cookies> {
    let session = LoginSession::new()?;
    let sign_in = session
        .client
        .get(SIGN_IN_URL)
        .send()
        .context("Failed to load login page")?;
    log::debug!("QR sign-in page HTTP {}", sign_in.status().as_u16());
    drop(sign_in);
    log_preparation_step(
        "device initialization",
        session
            .client
            .post(DEVICE_URL)
            .json(&json!({}))
            .timeout(INITIAL_TIMEOUT)
            .send(),
    );
    log_preparation_step(
        "login preparation",
        session
            .client
            .get(CAPTCHA_URL)
            .timeout(INITIAL_TIMEOUT)
            .send(),
    );

    let code_url = Url::parse(QRCODE_URL)?;
    let request = session.client.post(code_url.clone()).json(&json!({}));
    let data: Value = session
        .with_xsrf(request, &code_url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(reqwest::blocking::Response::json)
        .context("Failed to get QR code")?;
    let token = data["token"]
        .as_str()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            data["qrcode_token"]
                .as_str()
                .filter(|value| !value.is_empty())
        });
    let link = data["link"].as_str().filter(|value| !value.is_empty());
    let (Some(token), Some(link)) = (token, link) else {
        bail!("QR code API did not return token or link");
    };
    show_qr(directory, link);

    let mut scan_url = code_url;
    scan_url
        .path_segments_mut()
        .map_err(|()| anyhow::anyhow!("Invalid QR code API URL"))?
        .extend([token, "scan_info"]);
    session.poll(&scan_url, POLL_TIMEOUT)
}

fn log_preparation_step(step: &str, response: reqwest::Result<Response>) {
    match response {
        Ok(response) => log::debug!("QR {step} HTTP {}", response.status().as_u16()),
        Err(error) => log::debug!("QR {step} failed: {}", error.without_url()),
    }
}

fn show_qr(directory: &Path, link: &str) {
    let code = QrCode::new(link);
    if let Ok(code) = &code {
        match save_png(directory, code) {
            Ok(()) => display::hint(&format!(
                "二维码已保存至: {}（AI Agent 可读取并发送给用户扫码）",
                directory.join(PNG_FILE).display()
            )),
            Err(error) => log::debug!("Failed to save QR code image: {error:#}"),
        }
    }

    display::info("请使用知乎 App 扫描下方二维码登录");
    println!();
    if let Ok(code) = code {
        println!(
            "{}",
            render_half_blocks(code.width(), |x, y| code[(x, y)] == qrcode::Color::Dark)
        );
    } else {
        display::hint(&format!("若终端无法显示二维码，请用手机浏览器打开: {link}"));
    }
    println!();
    display::info("请在手机上点击「确认登录」…");
}

fn save_png(directory: &Path, code: &QrCode) -> Result<()> {
    let image = code.render::<Luma<u8>>().module_dimensions(10, 10).build();
    let mut file = private_tempfile(directory)?;
    DynamicImage::ImageLuma8(image).write_to(file.as_file_mut(), ImageFormat::Png)?;
    file.persist(directory.join(PNG_FILE))?;
    Ok(())
}

fn render_half_blocks(width: usize, is_dark: impl Fn(usize, usize) -> bool) -> String {
    const BORDER: usize = 2;
    if width == 0 {
        return String::new();
    }
    let padded_width = width + 2 * BORDER;
    let module_at = |x: usize, y: usize| {
        let span = BORDER..(BORDER + width);
        span.contains(&x) && span.contains(&y) && is_dark(x - BORDER, y - BORDER)
    };
    let mut output = String::new();
    for y in (0..padded_width).step_by(2) {
        if y > 0 {
            output.push('\n');
        }
        for x in 0..padded_width {
            output.push(match (module_at(x, y), module_at(x, y + 1)) {
                (false, false) => ' ',
                (true, false) => '▀',
                (false, true) => '▄',
                (true, true) => '█',
            });
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn qr_half_blocks_preserve_padding_and_bottom_row() {
        assert_eq!(render_half_blocks(0, |_, _| false), "");
        assert_eq!(
            render_half_blocks(2, |x, y| x == y),
            "      \n  ▀▄  \n      "
        );
        assert_eq!(render_half_blocks(2, |_, _| true), "      \n  ██  \n      ");
        assert_eq!(
            render_half_blocks(3, |_, y| y == 2),
            "       \n       \n  ▀▀▀  \n       "
        );
    }

    #[test]
    fn qr_confirmation_follows_python_status_precedence() -> Result<()> {
        assert!(!scan_confirmed(&json!({"status": 0}))?);
        assert!(!scan_confirmed(
            &json!({"status": 1, "login_status": "CONFIRMED", "user_id": "123"})
        )?);
        assert!(scan_confirmed(&json!({"status": "1", "user_id": 0}))?);
        assert!(scan_confirmed(&json!({"login_status": " success "}))?);
        assert!(scan_confirmed(&json!({"success": true}))?);
        let cookies = scan_cookies(&json!({
            "cookies": "z_c0=fake; _xsrf=x; d_c0=d; Path=/; Domain=.zhihu.com; Secure",
            "z_c0": "latest"
        }));
        assert!(has_required_cookies(&cookies));
        assert_eq!(cookies.len(), 3);
        assert_eq!(cookies.get("z_c0").map(String::as_str), Some("latest"));
        Ok(())
    }

    const SCAN_PATH: &str = "/qrcode/token/scan_info";
    const PROFILE_PATH: &str = "/api/v4/me";

    fn poll_fixture(
        responses: &'static [(&str, u16, &str, &str)],
    ) -> Result<(LoginSession, Url, thread::JoinHandle<Result<()>>)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let home = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
        let jar = Arc::new(Jar::default());
        jar.add_cookie_str("_xsrf=mock-xsrf; Path=/", &home);
        let session = LoginSession {
            client: Client::builder()
                .no_proxy()
                .cookie_provider(jar.clone())
                .build()?,
            jar,
            me: home.join(PROFILE_PATH)?,
            home,
        };
        let scan_url = session.home.join(SCAN_PATH)?;
        let server = thread::spawn(move || -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(4);
            for &(path, status, cookies, body) in responses {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error)
                            if error.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(error) => return Err(error).context("Missing QR poll request"),
                    }
                };
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut reader = BufReader::new(&stream);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                let request = request.to_ascii_lowercase();
                assert!(request.starts_with(&format!("get {path} ")));
                assert!(request.contains("x-xsrftoken: mock-xsrf\r\n"));
                write!(
                    stream,
                    "HTTP/1.1 {status} Fixture\r\nConnection: close\r\nContent-Length: {}\r\n{cookies}\r\n{body}",
                    body.len()
                )?;
            }
            Ok(())
        });
        Ok((session, scan_url, server))
    }

    #[test]
    fn qr_poll_retries_rejected_requests_until_the_session_arrives() -> Result<()> {
        let (session, scan_url, server) = poll_fixture(&[
            (SCAN_PATH, 403, "", r#"{"error":{"code":40352}}"#),
            (SCAN_PATH, 200, "", r#"{"status":1}"#),
            (
                SCAN_PATH,
                201,
                "Set-Cookie: z_c0=mock-session; Path=/; HttpOnly\r\nSet-Cookie: d_c0=mock-device; Path=/\r\n",
                r#"{"user_id":"42"}"#,
            ),
        ])?;
        let cookies = session.poll(&scan_url, Duration::from_secs(3))?;
        server.join().expect("QR fixture server did not panic")?;
        assert!(has_required_cookies(&cookies));
        assert_eq!(
            cookies.get("z_c0").map(String::as_str),
            Some("mock-session")
        );
        Ok(())
    }

    #[test]
    fn qr_poll_checks_profile_once_after_confirmation_without_session() -> Result<()> {
        let (session, scan_url, server) = poll_fixture(&[
            (
                SCAN_PATH,
                200,
                "",
                r#"{"user_id":"42","cookie":"z_c0=body; d_c0=body"}"#,
            ),
            (
                PROFILE_PATH,
                200,
                "Set-Cookie: z_c0=profile-session; Path=/; HttpOnly\r\nSet-Cookie: d_c0=profile-device; Path=/\r\n",
                "{}",
            ),
        ])?;
        let cookies = session.poll(&scan_url, Duration::from_secs(3))?;
        server.join().expect("QR fixture server did not panic")?;
        assert_eq!(
            cookies.get("z_c0").map(String::as_str),
            Some("profile-session")
        );
        Ok(())
    }

    #[test]
    fn qr_poll_requires_all_cookie_names_even_after_confirmation() -> Result<()> {
        let (session, scan_url, server) = poll_fixture(&[(
            SCAN_PATH,
            200,
            "Set-Cookie: z_c0=mock-session; Path=/; HttpOnly\r\n",
            r#"{"user_id":"42"}"#,
        )])?;
        let error = session
            .poll(&scan_url, Duration::from_secs(3))
            .expect_err("missing device cookie");
        server.join().expect("QR fixture server did not panic")?;
        assert_eq!(
            error.to_string(),
            "二维码登录超时或未完成确认（未获取到 z_c0）"
        );
        Ok(())
    }

    #[test]
    fn qr_png_contains_the_expected_quiet_zone() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let code = QrCode::new("https://www.zhihu.com/")?;
        save_png(dir.path(), &code)?;
        let image = image::open(dir.path().join(PNG_FILE))?.to_luma8();
        assert_eq!(image.width() as usize, (code.width() + 8) * 10);
        assert_eq!(*image.get_pixel(0, 0), Luma([255]));
        assert_eq!(*image.get_pixel(40, 40), Luma([0]));
        Ok(())
    }
}
