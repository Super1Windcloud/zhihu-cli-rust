use std::io::{self, Write as _};
use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use serde_json::Value;

use crate::client::{ImageInfo, ZhihuClient};
use crate::display::{
    format_count, hint, info, items, json, scalar, strip_html, success, table, text, warning,
};
use crate::{SilentExit, authenticated_client};

pub(crate) fn vote(answer_id: &str, neutral: bool) -> Result<()> {
    let client = authenticated_client()?;
    if neutral {
        client.vote_neutral(answer_id);
        success(&format!("Cancelled vote on answer {answer_id}"));
    } else {
        client.vote_up(answer_id);
        success(&format!("Upvoted answer {answer_id}"));
    }
    Ok(())
}

pub(crate) fn follow_question(question_id: &str, unfollow: bool) -> Result<()> {
    let client = authenticated_client()?;
    if unfollow {
        client.unfollow_question(question_id);
        success(&format!("Unfollowed question {question_id}"));
    } else {
        client.follow_question(question_id);
        success(&format!("Followed question {question_id}"));
    }
    Ok(())
}

pub(crate) fn collections(limit: i64, as_json: bool) -> Result<()> {
    let results = authenticated_client()?
        .get_collections(0, limit)
        .context("Failed to fetch collections")?;
    if as_json {
        return json(&results);
    }

    let collections = items(&results["data"]);
    if collections.is_empty() {
        info("No collections found");
        return Ok(());
    }

    let rows = collections
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let count = item.get("item_count").unwrap_or(&item["answer_count"]);
            vec![
                (index + 1).to_string(),
                item["title"].as_str().unwrap_or("—").to_owned(),
                format_count(count),
            ]
        })
        .collect::<Vec<_>>();
    table(" My Collections ", &["#", "Title", "Items"], &rows);
    Ok(())
}

fn notification_line(notification: &Value) -> String {
    let content = &notification["content"];
    let verb = text(&content["verb"]).trim();
    let target = strip_html(text(&content["target"]["text"]));
    let names = items(&content["actors"])
        .iter()
        .map(|actor| text(&actor["name"]))
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(", ");

    if !names.is_empty() && !verb.is_empty() {
        if target.is_empty() || target == format!("{names} {verb}") {
            return format!("{names} {verb}");
        }
        return format!("{names} {verb} · {target}");
    }
    if !target.is_empty() {
        return target;
    }
    if verb.is_empty() { "—" } else { verb }.to_owned()
}

pub(crate) fn notifications(limit: i64, offset: i64, as_json: bool) -> Result<()> {
    let results = authenticated_client()?
        .get_notifications(limit, offset, "all")
        .context("Failed to fetch notifications")?;
    if as_json {
        return json(&results);
    }

    let notifications = items(&results["data"]);
    if notifications.is_empty() {
        info("No notifications");
        return Ok(());
    }

    let rows = notifications
        .iter()
        .enumerate()
        .map(|(index, notification)| {
            let read = if notification["is_read"].as_bool().unwrap_or(false) {
                "✓"
            } else {
                "·"
            };
            vec![
                (index + 1).to_string(),
                read.to_owned(),
                notification_line(notification),
            ]
        })
        .collect::<Vec<_>>();
    table(" Notifications ", &["#", "Read", "Content"], &rows);

    let paging = &results["paging"];
    if !paging["is_end"].as_bool().unwrap_or(false)
        && let Ok(base) = Url::parse("https://www.zhihu.com/")
        && let Ok(next) = base.join(text(&paging["next"]))
        && let Some((_, offset)) = next
            .query_pairs()
            .find(|(key, value)| key == "offset" && !value.is_empty())
    {
        hint(&format!(
            "Next page: zhihu notifications --offset {offset} -l {limit}"
        ));
    }
    Ok(())
}

fn upload_images(client: &ZhihuClient, paths: &[PathBuf], source: &str) -> Result<Vec<ImageInfo>> {
    paths
        .iter()
        .map(|path| {
            info(&format!("Uploading image: {}", path.display()));
            client.upload_image(path, source)
        })
        .collect()
}

pub(crate) fn ask(title: &str, detail: &str, topics: &[String], paths: &[PathBuf]) -> Result<()> {
    let title = title.trim();
    ensure!(!title.is_empty(), "Title cannot be empty");

    let client = authenticated_client()?;
    let result = upload_images(&client, paths, "question")
        .and_then(|images| client.create_question(title, detail, topics, &images))
        .context("Failed to create question")?;
    let id = scalar(&result["id"]);
    if id.is_empty() || result["id"].as_i64() == Some(0) {
        warning("Question may have been created but no ID returned");
    } else {
        success(&format!(
            "Question created!  ID: {id}\n  https://www.zhihu.com/question/{id}"
        ));
    }
    Ok(())
}

pub(crate) fn pin(title: &str, content: &str, paths: &[PathBuf]) -> Result<()> {
    let title = title.trim();
    ensure!(!title.is_empty(), "Title cannot be empty");

    let client = authenticated_client()?;
    let result = upload_images(&client, paths, "pin")
        .and_then(|images| client.create_pin(title, content.trim(), &images))
        .context("Failed to create pin")?;
    let id = scalar(&result["id"]);
    if id.is_empty() || result["id"].as_i64() == Some(0) {
        warning("Pin may have been created but no ID returned");
    } else {
        success(&format!(
            "Pin published!  ID: {id}\n  https://www.zhihu.com/pin/{id}"
        ));
    }
    Ok(())
}

pub(crate) fn article(
    title: &str,
    content: &str,
    topics: &[String],
    paths: &[PathBuf],
) -> Result<()> {
    let title = title.trim();
    let content = content.trim();
    ensure!(!title.is_empty(), "Title cannot be empty");
    ensure!(!content.is_empty(), "Content cannot be empty");

    let client = authenticated_client()?;
    let body = format!("<p>{content}</p>");
    let result = upload_images(&client, paths, "article")
        .and_then(|images| client.create_article(title, &body, topics, &images))
        .context("Failed to publish article")?;
    let id = scalar(&result["id"]);
    if id.is_empty() || result["id"].as_i64() == Some(0) {
        warning("Article may have been published but no ID returned");
    } else {
        success(&format!(
            "Article published!  ID: {id}\n  https://zhuanlan.zhihu.com/p/{id}"
        ));
    }
    Ok(())
}

pub(crate) enum DeleteKind {
    Question,
    Pin,
    Article,
}

pub(crate) fn delete(kind: DeleteKind, id: &str, yes: bool) -> Result<()> {
    let (label, result_label) = match kind {
        DeleteKind::Question => ("question", "Question"),
        DeleteKind::Pin => ("pin", "Pin"),
        DeleteKind::Article => ("article", "Article"),
    };
    if !yes && !confirm_delete(label, id)? {
        eprintln!("Aborted!");
        return Err(SilentExit.into());
    }

    let client = authenticated_client()?;
    let deleted = match kind {
        DeleteKind::Question => client.delete_question(id),
        DeleteKind::Pin => client.delete_pin(id),
        DeleteKind::Article => client.delete_article(id),
    }
    .context("Delete failed")?;
    ensure!(deleted, "Delete request was not accepted by the server");
    success(&format!("{result_label} {id} deleted"));
    Ok(())
}

fn confirm_delete(label: &str, id: &str) -> Result<bool> {
    let mut response = String::new();
    loop {
        print!("Delete {label} {id}? This cannot be undone. [y/N]: ");
        io::stdout().flush()?;
        response.clear();
        match io::stdin().read_line(&mut response) {
            Ok(0) => return Ok(false),
            Ok(_) => match response.trim().to_ascii_lowercase().as_str() {
                "y" | "yes" => return Ok(true),
                "n" | "no" | "" => return Ok(false),
                _ => println!("Error: invalid input"),
            },
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(false),
            Err(error) => bail!("Failed to read confirmation: {error}"),
        }
    }
}
