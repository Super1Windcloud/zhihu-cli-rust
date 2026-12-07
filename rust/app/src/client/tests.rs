use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use reqwest::cookie::CookieStore;
use serde_json::json;

use super::{
    Client, Cookies, Endpoints, LoginError, Url, Value, ZhihuClient, cookie_jar, endpoint,
};

const MOCK_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug)]
pub(super) struct Request {
    pub(super) method: String,
    pub(super) target: String,
    pub(super) body: Value,
}

pub(super) fn mock_client(responses: Vec<(u16, Value)>) -> (ZhihuClient, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind API fixture");
    listener.set_nonblocking(true).expect("nonblocking accept");
    let address = listener.local_addr().expect("fixture address");
    let background = thread::spawn(move || {
        responses
            .into_iter()
            .map(|(status, value)| {
                let (mut stream, _) = accept(&listener);
                stream
                    .set_read_timeout(Some(MOCK_TIMEOUT))
                    .expect("set read deadline");
                stream
                    .set_write_timeout(Some(MOCK_TIMEOUT))
                    .expect("set write deadline");
                let request = read_request(&mut stream);
                let body = if status == 204 {
                    String::new()
                } else {
                    value.to_string()
                };
                write!(
                    stream,
                    "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .expect("write fixture response");
                request
            })
            .collect()
    });
    let parse_url =
        |path: &str| Url::parse(&format!("http://{address}{path}")).expect("fixture URL");
    let client = ZhihuClient {
        session: Client::builder()
            .no_proxy()
            .timeout(MOCK_TIMEOUT)
            .build()
            .expect("fixture client"),
        urls: Endpoints {
            v4: parse_url("/api/v4"),
            v3: parse_url("/api/v3"),
            zhuanlan: parse_url("/api"),
            images: parse_url("/images"),
            oss: parse_url("/oss"),
        },
    };
    (client, background)
}

fn accept(listener: &TcpListener) -> (TcpStream, std::net::SocketAddr) {
    let deadline = Instant::now() + MOCK_TIMEOUT;
    loop {
        match listener.accept() {
            Ok(connection) => return connection,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "expected another API request");
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("API fixture accept failed: {error}"),
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Request {
    let mut reader = BufReader::new(stream);
    let mut first_line = String::new();
    reader
        .read_line(&mut first_line)
        .expect("read request line");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().expect("request method").to_owned();
    let target = parts.next().expect("request target").to_owned();
    let mut size = 0;
    loop {
        let mut line = String::new();
        let length = reader.read_line(&mut line).expect("read request header");
        assert_ne!(length, 0, "fixture received incomplete headers");
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            size = value.trim().parse().expect("numeric content length");
        }
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).expect("read request body");
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("JSON request")
    };
    Request {
        method,
        target,
        body,
    }
}

#[test]
fn search_sends_the_original_query_and_decodes_json() {
    let expected = json!({"data": [{"id": 18_446_744_073_709_551_617_u128, "title": "工具 🛠"}]});
    let (client, server) = mock_client(vec![(200, expected.clone())]);
    let result = client
        .search("中文 🌐", "people", "10", "20")
        .expect("search results");
    assert_eq!(result, expected);
    assert_eq!(result["data"][0]["id"].to_string(), "18446744073709551617");
    let requests = server.join().expect("fixture finished");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].target,
        concat!(
            "/api/v4/search_v3?gk_version=gz-gaokao&t=people&q=%E4%B8%AD%E6%96%87+%F0%9F%8C%90",
            "&correction=1&offset=10&limit=20&filter_fields=lc_idx&lc_idx=0&show_all_topics=0&search_source=Normal"
        )
    );
}

#[test]
fn hot_list_falls_back_on_non_auth_failure_and_wraps_arrays() {
    let (client, server) = mock_client(vec![(500, json!({})), (200, json!([{"id": 42}]))]);
    assert_eq!(
        client.get_hot_list("9").expect("fallback result"),
        json!({"data": [{"id": 42}]})
    );
    let requests = server.join().expect("fixture finished");
    assert_eq!(
        requests[0].target,
        "/api/v4/creators/rank/hot?domain=0&limit=9"
    );
    assert_eq!(
        requests[1].target,
        "/api/v3/feed/topstory/hot-lists/total?limit=9"
    );

    for status in [401, 403] {
        let (client, server) = mock_client(vec![(status, json!({}))]);
        let error = client.get_hot_list("9").expect_err("auth error");
        assert!(error.downcast_ref::<LoginError>().is_some());
        assert_eq!(server.join().expect("fixture finished").len(), 1);
    }
}

#[test]
fn writes_use_the_expected_methods_and_status_rules() {
    let (client, server) =
        mock_client(vec![(200, json!({})), (204, Value::Null), (403, json!({}))]);
    assert!(client.vote_neutral("55"));
    assert!(client.unfollow_question("42"));
    assert_eq!(
        client
            .delete_article("123")
            .expect_err("permission denied")
            .to_string(),
        "No permission to delete this article"
    );
    let requests = server.join().expect("fixture finished");
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/api/v4/answers/55/voters");
    assert_eq!(requests[0].body, json!({"type": "neutral"}));
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].target, "/api/v4/questions/42/followers");
    assert_eq!(requests[2].target, "/api/articles/123");
}

#[test]
fn credentials_and_untrusted_path_segments_stay_scoped() {
    let cookies: Cookies = [("d_c0".into(), "fake".into())].into_iter().collect();
    let jar = cookie_jar(&cookies).expect("build cookie jar");
    let parse = |url| Url::parse(url).expect("literal URL");
    assert!(
        jar.cookies(&parse("https://api.zhihu.com/images"))
            .is_some()
    );
    assert!(
        jar.cookies(&parse("http://www.zhihu.com/api/v4/me"))
            .is_none()
    );
    assert!(jar.cookies(&parse("https://notzhihu.com/")).is_none());
    assert!(
        jar.cookies(&parse("https://zhihu-pics-upload.zhimg.com/"))
            .is_none()
    );
    let base = parse("https://www.zhihu.com/api/v4");
    let url = endpoint(&base, &["members", "用户/额外?foo#bar"]).expect("encoded token");
    assert_eq!(
        url.path(),
        "/api/v4/members/%E7%94%A8%E6%88%B7%2F%E9%A2%9D%E5%A4%96%3Ffoo%23bar"
    );
    assert!(endpoint(&base, &["members", ".."]).is_err());
}
