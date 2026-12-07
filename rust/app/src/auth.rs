mod qrcode;

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use indexmap::IndexMap;
use reqwest::Url;
use reqwest::cookie::{CookieStore, Jar};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tempfile::NamedTempFile;

use crate::SilentExit;
use crate::client::{ZhihuClient, browser_headers, cookie_jar, http_builder};
use crate::display;

pub(crate) type Cookies = IndexMap<String, String>;

const COOKIE_FILE: &str = "cookies.json";
const REQUIRED_COOKIES: [&str; 3] = ["z_c0", "_xsrf", "d_c0"];
const HOME_URL: &str = "https://www.zhihu.com/";

#[derive(Deserialize, Serialize)]
struct SavedCookies<T> {
    cookies: T,
}

fn config_dir() -> Result<PathBuf> {
    env::home_dir()
        .filter(|path| !path.as_os_str().is_empty())
        .map(|path| path.join(".zhihu-cli"))
        .context("Cannot find the home directory")
}

fn read_cookies(directory: &Path) -> Result<Option<Cookies>> {
    let path = directory.join(COOKIE_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Failed to read saved cookies"),
    };

    let Ok(SavedCookies { cookies }) = serde_json::from_slice::<SavedCookies<Cookies>>(&bytes)
    else {
        log::debug!("Ignoring unreadable saved cookie JSON");
        return Ok(None);
    };
    Ok(Some(cookies))
}

fn save_cookies(directory: &Path, cookies: &Cookies) -> Result<()> {
    let mut file = private_tempfile(directory)?;
    serde_json::to_writer_pretty(file.as_file_mut(), &SavedCookies { cookies })
        .context("Failed to write cookies")?;
    file.as_file()
        .sync_all()
        .context("Failed to sync cookies")?;
    file.persist(directory.join(COOKIE_FILE))
        .context("Failed to save cookies")?;
    Ok(())
}

fn private_tempfile(directory: &Path) -> Result<NamedTempFile> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(directory)
        .context("Failed to create the config directory")?;
    NamedTempFile::new_in(directory).context("Failed to create a temporary config file")
}

fn remove_cookies(directory: &Path) -> Result<bool> {
    match fs::remove_file(directory.join(COOKIE_FILE)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("Failed to remove saved cookies"),
    }
}

fn parse_cookies(header: &str) -> Cookies {
    header
        .split(';')
        .filter_map(|entry| entry.split_once('='))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

fn has_required_cookies(cookies: &Cookies) -> bool {
    REQUIRED_COOKIES
        .iter()
        .all(|name| cookies.contains_key(*name))
}

fn cookies_for_url(jar: &Jar, url: &Url) -> Cookies {
    jar.cookies(url)
        .and_then(|header| header.to_str().ok().map(parse_cookies))
        .unwrap_or_default()
}

fn refresh_cookies(cookies: &Cookies) -> Result<Option<Cookies>> {
    let url = Url::parse(HOME_URL)?;
    let jar = cookie_jar(cookies)?;
    let client = http_builder(browser_headers())
        .cookie_provider(jar.clone())
        .build()?;
    let response = client.get(url.clone()).send()?;

    let mut received = cookies_for_url(&jar, &url);
    received.extend(cookies_for_url(&jar, response.url()));
    let mut merged = cookies.clone();
    for name in ["_xsrf", "d_c0"] {
        if let Some(value) = received.shift_remove(name) {
            merged.insert(name.to_owned(), value);
        }
    }
    Ok(has_required_cookies(&merged).then_some(merged))
}

pub(crate) fn load_cookies() -> Result<Option<Cookies>> {
    let directory = config_dir()?;
    load_cookies_from(&directory)
}

fn load_cookies_from(directory: &Path) -> Result<Option<Cookies>> {
    let Some(cookies) = read_cookies(directory)? else {
        return Ok(None);
    };
    if has_required_cookies(&cookies) {
        return Ok(Some(cookies));
    }
    if !cookies.contains_key("z_c0") {
        return Ok(None);
    }

    match refresh_cookies(&cookies) {
        Ok(Some(merged)) => {
            // A command may have logged in or out while this request was in flight.
            let current = read_cookies(directory)?;
            if current.as_ref() == Some(&cookies) {
                save_cookies(directory, &merged)?;
                Ok(Some(merged))
            } else {
                Ok(current.filter(has_required_cookies))
            }
        }
        Ok(None) => Ok(None),
        Err(_) => {
            log::debug!("Failed to refresh saved session cookies");
            Ok(None)
        }
    }
}

fn verified(cookies: &Cookies) -> Option<bool> {
    let info = ZhihuClient::new(cookies).ok()?.get_self_info().ok()?;
    let fields = info.as_object()?;
    if fields.is_empty() {
        return None;
    }
    let name = display::text(&info["name"]);
    Some((!name.is_empty() && name != "知乎用户") || truthy(&info["id"]))
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|number| number != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

pub(crate) fn login(qrcode: bool, cookie: Option<&str>) -> Result<()> {
    if let Some(cookie) = cookie {
        let cookies = parse_cookies(cookie);
        if !has_required_cookies(&cookies) {
            bail!("Invalid cookie — must contain z_c0, _xsrf, d_c0");
        }
        save_cookies(&config_dir()?, &cookies)?;
        display::success("Cookie saved");
        return Ok(());
    }

    let directory = config_dir()?;
    if !qrcode && let Some(cookies) = load_cookies_from(&directory)? {
        match verified(&cookies) {
            Some(true) => {
                display::success("Already authenticated (saved cookie)");
                return Ok(());
            }
            Some(false) => {
                display::warning("Saved cookie expired or invalid");
                remove_cookies(&directory)?;
            }
            None => {
                display::warning("Cannot verify cookie — keeping existing session");
                return Ok(());
            }
        }
    }

    display::info("Launching QR code login…");
    let cookies =
        qrcode::login(&directory).map_err(|error| anyhow::anyhow!("Login failed: {error:#}"))?;
    if verified(&cookies) == Some(false) {
        bail!("Login completed but session is invalid — please retry");
    }
    save_cookies(&directory, &cookies)?;
    display::success("Login successful — cookie saved");
    Ok(())
}

pub(crate) fn logout() -> Result<()> {
    if remove_cookies(&config_dir()?)? {
        display::success("Logged out — removed: cookies.json");
    } else {
        display::warning("No saved credentials to clear");
    }
    Ok(())
}

pub(crate) fn status() -> Result<()> {
    let authenticated =
        read_cookies(&config_dir()?)?.is_some_and(|cookies| has_required_cookies(&cookies));
    if !authenticated {
        display::error("Not authenticated");
        display::hint("Run zhihu login --qrcode or zhihu login --cookie");
        return Err(SilentExit.into());
    }
    display::success("Authenticated (saved cookie)");
    display::hint("Run zhihu whoami to view profile");
    Ok(())
}

pub(crate) fn whoami(as_json: bool) -> Result<()> {
    let cookies = load_cookies()?.context("Not authenticated — run zhihu login")?;
    let result = ZhihuClient::new(&cookies).and_then(|client| client.get_self_info());
    let info = result.map_err(|error| anyhow::anyhow!("Failed to fetch profile: {error:#}"))?;
    if as_json {
        return display::json(&info);
    }

    let name = info["name"].as_str().unwrap_or("Unknown");
    let token = display::text(&info["url_token"]);
    let description = display::strip_html(display::text(&info["description"]));
    let mut rows = Vec::new();
    if !token.is_empty() {
        rows.push(vec!["ID".to_owned(), format!("@{token}")]);
    }
    let headline = display::text(&info["headline"]);
    if !headline.is_empty() {
        rows.push(vec!["Headline".to_owned(), headline.to_owned()]);
    }
    if !description.is_empty() {
        rows.push(vec![
            "Bio".to_owned(),
            description.chars().take(80).collect(),
        ]);
    }
    let default_gender = Value::from(-1);
    let gender_value = info.get("gender").unwrap_or(&default_gender);
    let gender = match gender_value.as_i64() {
        Some(0) => "Male".to_owned(),
        Some(1) => "Female".to_owned(),
        Some(-1) => "—".to_owned(),
        _ => display::scalar(gender_value),
    };
    rows.push(vec!["Gender".to_owned(), gender]);
    let zero = Value::from(0);
    for (label, field) in [
        ("Answers", "answer_count"),
        ("Articles", "articles_count"),
        ("Followers", "follower_count"),
        ("Following", "following_count"),
        ("Upvotes", "voteup_count"),
        ("Thanks", "thanked_count"),
    ] {
        rows.push(vec![
            label.to_owned(),
            display::format_count(info.get(field).unwrap_or(&zero)),
        ]);
    }
    println!();
    display::table(&format!("  {name}  "), &[], &rows);
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_cookies_handles_whitespace_duplicates_and_equals() {
        let cookies = parse_cookies(" z_c0=original; invalid; _xsrf =a=b= ; d_c0=x ; z_c0=new");
        assert_eq!(cookies.get("z_c0").map(String::as_str), Some("new"));
        assert_eq!(cookies.get("_xsrf").map(String::as_str), Some("a=b="));
        assert!(has_required_cookies(&cookies));
        assert_eq!(cookies.len(), 3);
        assert!(!has_required_cookies(&parse_cookies("_xsrf=abc; d_c0=d")));
    }

    #[test]
    fn cookie_file_matches_existing_format_and_logout_is_idempotent() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join(".zhihu-cli");
        let cookies = parse_cookies("z_c0=fake; _xsrf=x; d_c0=d");
        assert!(read_cookies(&dir)?.is_none());
        save_cookies(&dir, &cookies)?;
        assert_eq!(read_cookies(&dir)?, Some(cookies));
        let path = dir.join(COOKIE_FILE);
        let stored: Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(
            stored,
            json!({"cookies": {"z_c0": "fake", "_xsrf": "x", "d_c0": "d"}})
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        }
        fs::write(&path, b"not JSON")?;
        assert!(read_cookies(&dir)?.is_none());
        assert!(remove_cookies(&dir)?);
        assert!(!remove_cookies(&dir)?);
        Ok(())
    }
}
