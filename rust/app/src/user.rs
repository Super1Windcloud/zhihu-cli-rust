use anyhow::{Context, Result};
use serde_json::Value;

use crate::authenticated_client;
use crate::display::{
    format_count, info, items, json, object, require_object, strip_html, table, text,
};

pub(crate) fn user(url_token: &str, as_json: bool) -> Result<()> {
    let profile = authenticated_client()?
        .get_user_profile(url_token)
        .context("Failed to fetch user")?;
    if as_json {
        return json(&profile);
    }
    require_object(&profile)?;

    let mut rows = vec![vec![
        "Name".to_owned(),
        profile.get("name").map_or("Unknown", text).to_owned(),
    ]];
    let headline = text(&profile["headline"]);
    if !headline.is_empty() {
        rows.push(vec!["Headline".to_owned(), headline.to_owned()]);
    }
    let description = strip_html(text(&profile["description"]));
    if !description.is_empty() {
        rows.push(vec!["Bio".to_owned(), description]);
    }
    rows.extend(
        [
            ("Answers", "answer_count"),
            ("Articles", "articles_count"),
            ("Followers", "follower_count"),
            ("Following", "following_count"),
            ("Upvotes", "voteup_count"),
        ]
        .into_iter()
        .map(|(label, key)| vec![label.to_owned(), format_count(&profile[key])]),
    );

    table(&format!("@{url_token}"), &[], &rows);
    Ok(())
}

pub(crate) fn user_answers(url_token: &str, limit: &str, as_json: bool) -> Result<()> {
    let results = authenticated_client()?
        .get_user_answers(url_token, "0", limit, "created")
        .and_then(object)
        .context("Failed to fetch answers")?;
    show_list(
        &results,
        as_json,
        "No answers found",
        &format!("Answers by @{url_token}"),
        &["#", "Question", "Upvotes"],
        |answer, index| {
            vec![
                index.to_string(),
                strip_html(answer["question"].get("title").map_or("—", text)),
                format_count(&answer["voteup_count"]),
            ]
        },
    )
}

pub(crate) fn user_articles(url_token: &str, limit: &str, as_json: bool) -> Result<()> {
    let results = authenticated_client()?
        .get_user_articles(url_token, "0", limit, "created")
        .and_then(object)
        .context("Failed to fetch articles")?;
    show_list(
        &results,
        as_json,
        "No articles found",
        &format!("Articles by @{url_token}"),
        &["#", "Title", "Upvotes"],
        |article, index| {
            vec![
                index.to_string(),
                strip_html(article.get("title").map_or("—", text)),
                format_count(&article["voteup_count"]),
            ]
        },
    )
}

pub(crate) fn followers(url_token: &str, limit: &str, as_json: bool) -> Result<()> {
    let results = authenticated_client()?
        .get_followers(url_token, "0", limit)
        .and_then(object)
        .context("Failed to fetch followers")?;
    show_list(
        &results,
        as_json,
        "No followers found",
        &format!("Followers of @{url_token}"),
        &["#", "Name", "Headline", "Followers"],
        person_row,
    )
}

pub(crate) fn following(url_token: &str, limit: &str, as_json: bool) -> Result<()> {
    let results = authenticated_client()?
        .get_following(url_token, "0", limit)
        .and_then(object)
        .context("Failed to fetch following")?;
    show_list(
        &results,
        as_json,
        "No following found",
        &format!("@{url_token} Follows"),
        &["#", "Name", "Headline", "Followers"],
        person_row,
    )
}

fn person_row(person: &Value, index: usize) -> Vec<String> {
    vec![
        index.to_string(),
        person.get("name").map_or("—", text).to_owned(),
        text(&person["headline"]).to_owned(),
        format_count(&person["follower_count"]),
    ]
}

fn show_list(
    results: &Value,
    as_json: bool,
    empty_message: &str,
    title: &str,
    headers: &[&str],
    row: impl Fn(&Value, usize) -> Vec<String>,
) -> Result<()> {
    if as_json {
        return json(results);
    }
    let data = items(&results["data"]);
    if data.is_empty() {
        info(empty_message);
        return Ok(());
    }

    let rows: Vec<_> = data
        .iter()
        .enumerate()
        .map(|(index, item)| row(item, index + 1))
        .collect();
    table(title, headers, &rows);
    Ok(())
}
