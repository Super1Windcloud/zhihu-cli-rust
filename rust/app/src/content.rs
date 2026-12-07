use anyhow::{Context, Result};
use serde_json::Value;

use crate::authenticated_client;
use crate::client::ZhihuClient;
use crate::display::{
    error, format_count, info, items, json, scalar, stats, strip_html, table, text,
};

const UNKNOWN: &str = "—";

pub(crate) fn search(
    query: &str,
    search_type: &str,
    limit: i64,
    answers: i64,
    as_json: bool,
) -> Result<()> {
    let client = authenticated_client()?;
    let results = client
        .search(query, search_type, 0, limit)
        .context("Search failed")?;
    if as_json {
        return json(&results);
    }

    let data = items(&results["data"]);
    if data.is_empty() {
        info(&format!("No results for \"{query}\""));
        return Ok(());
    }

    for (index, item) in data.iter().enumerate() {
        let object = item.get("object").unwrap_or(item);
        let kind = item
            .get("type")
            .or_else(|| object.get("type"))
            .map_or(UNKNOWN, text);
        let id = object.get("id").map_or_else(|| UNKNOWN.to_owned(), scalar);
        let title = strip_html(
            object
                .get("title")
                .or_else(|| object.get("name"))
                .map_or(UNKNOWN, text),
        );

        println!("\n  {}.  {title}  ", index + 1);
        println!("  ID: {id}");
        if let Some(followers) = object.get("follower_count") {
            println!("  {} followers", format_count(followers));
        } else if let Some(excerpt) = object.get("excerpt") {
            println!("  {}", strip_html(text(excerpt)));
        } else if let Some(answer_count) = object.get("answer_count") {
            println!("  {} answers", format_count(answer_count));
        }

        if answers > 0 && kind == "search_result" && id != UNKNOWN {
            let question_id = object["question"].get("id").map_or(id, scalar);
            if let Ok(page) = client.get_question_answers(&question_id, 0, answers, "default") {
                print_answer_previews(items(&page["data"]));
            }
        }
    }
    println!();
    Ok(())
}

pub(crate) fn hot(limit: i64, answers: i64, as_json: bool) -> Result<()> {
    let client = authenticated_client()?;
    let results = client
        .get_hot_list(limit)
        .context("Failed to fetch hot list")?;
    if as_json {
        return json(&results);
    }

    let data = items(&results["data"]);
    if data.is_empty() {
        info("Hot list is empty");
        return Ok(());
    }

    for (index, item) in data.iter().enumerate() {
        let target = item
            .get("target")
            .or_else(|| item.get("question"))
            .unwrap_or(item);
        let title = strip_html(target.get("title").map_or(UNKNOWN, text));
        let detail = text(&item["detail_text"]);
        let reaction = &item["reaction"];
        let heat = reaction.get("pv").or_else(|| reaction.get("new_pv"));
        let heat = if !detail.is_empty() {
            detail.to_owned()
        } else if let Some(views) = heat.filter(|value| is_nonzero(value)) {
            format!("{} views", format_count(views))
        } else {
            UNKNOWN.to_owned()
        };

        println!("\n  {}. {title}  ", index + 1);
        println!("  {heat}");

        if answers > 0 && is_nonzero(&target["id"]) {
            let question_id = scalar(&target["id"]);
            let page = client.get_question_answers(&question_id, 0, answers, "default");
            let data = page.as_ref().map_or(&[][..], |value| items(&value["data"]));
            if data.is_empty() {
                println!("    No answers");
            } else {
                print_answer_previews(data);
            }
        }
    }
    println!();
    Ok(())
}

fn print_answer_previews(data: &[Value]) {
    for answer in data {
        let author = answer["author"].get("name").map_or(UNKNOWN, text);
        let excerpt = strip_html(text(answer.get("excerpt").unwrap_or(&answer["content"])));
        let upvotes = format_count(&answer["voteup_count"]);
        println!("    {author}: {excerpt}  {upvotes} upvotes");
    }
}

fn is_nonzero(value: &Value) -> bool {
    match value {
        Value::Number(count) => count.as_f64().is_some_and(|number| number != 0.0),
        Value::String(count) => !count.is_empty(),
        Value::Bool(flag) => *flag,
        _ => false,
    }
}

pub(crate) fn question(question_id: &str, as_json: bool) -> Result<()> {
    let client = authenticated_client()?;
    let question = client
        .get_question(question_id)
        .context("Failed to fetch question")?;
    if as_json {
        return json(&question);
    }

    let title = strip_html(question.get("title").map_or(UNKNOWN, text));
    let detail = strip_html(text(&question["detail"]));
    println!("\n  {title}  \n");
    if !detail.is_empty() && detail != UNKNOWN {
        println!("{detail}\n");
    }
    println!(
        "{}\n",
        stats(&[
            ("Answers", &question["answer_count"]),
            ("Followers", &question["follower_count"]),
            ("Views", &question["visit_count"]),
        ])
    );
    Ok(())
}

pub(crate) fn answers(question_id: &str, limit: i64, as_json: bool, sort_by: &str) -> Result<()> {
    let client = authenticated_client()?;
    let results = client
        .get_question_answers(question_id, 0, limit, sort_by)
        .context("Failed to fetch answers")?;
    if as_json {
        return json(&results);
    }

    let data = items(&results["data"]);
    if data.is_empty() {
        info("No answers yet");
        return Ok(());
    }

    let rows: Vec<_> = data
        .iter()
        .enumerate()
        .map(|(index, answer)| {
            let author = answer["author"].get("name").map_or("Anonymous", text);
            let excerpt = answer
                .get("excerpt")
                .or_else(|| answer.get("content"))
                .map_or(UNKNOWN, text);
            vec![
                (index + 1).to_string(),
                author.to_owned(),
                strip_html(excerpt),
                format_count(&answer["voteup_count"]),
            ]
        })
        .collect();
    table(
        &format!("Answers — Q{question_id}"),
        &["#", "Author", "Excerpt", "Upvotes"],
        &rows,
    );
    Ok(())
}

pub(crate) fn answer(answer_id: &str, as_json: bool, comments: bool, limit: i64) -> Result<()> {
    let client = authenticated_client()?;
    let answer = client
        .get_answer(answer_id)
        .context("Failed to fetch answer")?;
    if as_json {
        return json(&answer);
    }

    let author = answer["author"].get("name").map_or("Anonymous", text);
    let body = strip_html(answer.get("content").map_or(UNKNOWN, text));
    println!("\n  Answer by {author}  \n\n{body}\n");
    println!(
        "{}\n",
        stats(&[
            ("Upvotes", &answer["voteup_count"]),
            ("Comments", &answer["comment_count"]),
        ])
    );

    if comments {
        let data = collect_answer_comments(limit, |offset, page_size| {
            client.get_answer_comments(answer_id, offset, page_size, "normal")
        });
        match data {
            Ok(data) if data.is_empty() => info("No comments"),
            Ok(data) => {
                print_comments(&data, "  ");
                println!();
            }
            Err(err) => error(&format!("Failed to fetch comments: {err:#}")),
        }
    }
    Ok(())
}

fn collect_answer_comments(
    limit: i64,
    mut fetch: impl FnMut(i64, i64) -> Result<Value>,
) -> Result<Vec<Value>> {
    const PAGE_SIZE: i64 = 20;
    let mut all = Vec::new();
    let mut offset = 0_i64;
    loop {
        let mut page = fetch(offset, if limit > 0 { limit } else { PAGE_SIZE })?;
        let Some(Value::Array(data)) = page.get_mut("data").map(Value::take) else {
            break;
        };

        let page_count = i64::try_from(data.len()).context("Too many comments")?;
        all.extend(data);
        if limit > 0 || page_count == 0 || page["paging"].get("is_end").is_none_or(is_nonzero) {
            break;
        }
        offset = offset
            .checked_add(page_count)
            .context("Too many comments")?;
    }
    Ok(all)
}

fn print_comments(data: &[Value], indent: &str) {
    for (index, comment) in data.iter().enumerate() {
        let body = strip_html(text(&comment["content"]));
        let likes = format_count(&comment["vote_count"]);
        println!("{indent}{}. {body}  {likes} likes", index + 1);
    }
}

pub(crate) fn feed(limit: i64, as_json: bool) -> Result<()> {
    let client = authenticated_client()?;
    let results = client.get_feed(limit).context("Failed to fetch feed")?;
    if as_json {
        return json(&results);
    }

    let data = items(&results["data"]);
    if data.is_empty() {
        info("Feed is empty");
        return Ok(());
    }

    let rows: Vec<_> = data
        .iter()
        .map(|item| {
            let entry = FeedEntry::new(&item["target"]);
            vec![
                entry.id,
                entry.kind.to_owned(),
                entry.title,
                entry.author.to_owned(),
            ]
        })
        .collect();
    table(
        "Recommended Feed",
        &["ID", "Type", "Title / Excerpt", "Author"],
        &rows,
    );
    Ok(())
}

pub(crate) fn feeds(limit: i64, comment_limit: i64) -> Result<()> {
    let client = authenticated_client()?;
    let results = client.get_feed(limit).context("Failed to fetch feed")?;
    let data = items(&results["data"]);
    if data.is_empty() {
        info("Feed is empty");
        return Ok(());
    }

    for (index, item) in data.iter().enumerate() {
        let target = &item["target"];
        let FeedEntry {
            id,
            kind,
            title,
            author,
        } = FeedEntry::new(target);
        println!("\n  {}.  {title}  ", index + 1);
        println!("  ID: {id}  Author: {author}");

        let body = if kind == "answer" {
            client.get_answer(&id).map_or_else(
                |_| strip_html(text(&target["excerpt"])),
                |answer| strip_html(text(&answer["content"])),
            )
        } else {
            strip_html(text(target.get("content").unwrap_or(&target["excerpt"])))
        };
        if !body.is_empty() {
            println!("  {body}");
        }
        if comment_limit > 0 && kind == "answer" {
            print_feed_comments(&client, &id, comment_limit);
        }
    }
    println!();
    Ok(())
}

struct FeedEntry<'a> {
    id: String,
    kind: &'a str,
    title: String,
    author: &'a str,
}

impl<'a> FeedEntry<'a> {
    fn new(target: &'a Value) -> Self {
        let title = [&target["title"], &target["question"]["title"]]
            .into_iter()
            .map(text)
            .find(|title| !title.is_empty());
        let title = match title {
            Some(title) => strip_html(title),
            None => strip_html(&strip_html(target.get("excerpt").map_or(UNKNOWN, text))),
        };
        Self {
            id: target.get("id").map_or_else(|| UNKNOWN.to_owned(), scalar),
            kind: target.get("type").map_or(UNKNOWN, text),
            title,
            author: target["author"].get("name").map_or(UNKNOWN, text),
        }
    }
}

fn print_feed_comments(client: &ZhihuClient, answer_id: &str, limit: i64) {
    let page = client.get_answer_comments(answer_id, 0, limit, "normal");
    let data = page.as_ref().map_or(&[][..], |value| items(&value["data"]));
    if data.is_empty() {
        println!("    No comments");
    } else {
        print_comments(data, "    ");
    }
}

pub(crate) fn topic(topic_id: &str, as_json: bool) -> Result<()> {
    let client = authenticated_client()?;
    let topic = client
        .get_topic(topic_id)
        .context("Failed to fetch topic")?;
    if as_json {
        return json(&topic);
    }

    let name = topic.get("name").map_or(UNKNOWN, text);
    let intro = strip_html(text(&topic["introduction"]));
    println!("\n  # {name}  ");
    if !intro.is_empty() {
        println!("\n{intro}");
    }
    println!(
        "\n{}",
        stats(&[
            ("Followers", &topic["followers_count"]),
            ("Questions", &topic["questions_count"]),
        ])
    );

    if let Ok(results) = client.get_topic_hot_questions(topic_id, 0, 10) {
        let data = items(&results["data"]);
        if !data.is_empty() {
            let rows: Vec<_> = data
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    vec![
                        (index + 1).to_string(),
                        strip_html(item.get("title").map_or(UNKNOWN, text)),
                        format_count(&item["answer_count"]),
                    ]
                })
                .collect();
            table("Hot Questions", &["#", "Question", "Answers"], &rows);
            return Ok(());
        }
    }
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{FeedEntry, collect_answer_comments};

    #[test]
    fn comments_advance_by_result_count_and_stop_on_empty_page() {
        let mut requests = Vec::new();
        let comments = collect_answer_comments(0, |offset, limit| {
            requests.push((offset, limit));
            Ok(match offset {
                0 => json!({"data": [{"id": 1}, {"id": 2}], "paging": {"is_end": false}}),
                2 => json!({"data": [{"id": 3}], "paging": {"is_end": false}}),
                _ => json!({"data": [], "paging": {"is_end": false}}),
            })
        })
        .expect("mocked comment pages are valid");
        assert_eq!(requests, [(0, 20), (2, 20), (3, 20)]);
        assert_eq!(
            comments,
            [json!({"id": 1}), json!({"id": 2}), json!({"id": 3})]
        );
    }

    #[test]
    fn comments_with_an_explicit_limit_request_a_single_page() {
        let mut requests = Vec::new();
        let comments = collect_answer_comments(2, |offset, limit| {
            requests.push((offset, limit));
            Ok(json!({"data": [{"id": 1}], "paging": {"is_end": false}}))
        })
        .expect("mocked comment page is valid");
        assert_eq!(requests, [(0, 2)]);
        assert_eq!(comments, [json!({"id": 1})]);
    }

    #[test]
    fn feed_title_falls_back_to_question_then_excerpt() {
        let question = json!({"id": 123, "type": "answer", "title": "", "question": {"title": "<em>如何入门 Rust？</em>"}, "excerpt": "简介"});
        let entry = FeedEntry::new(&question);
        assert_eq!(entry.id, "123");
        assert_eq!(entry.title, "如何入门 Rust？");

        let excerpt = json!({"excerpt": "&lt;em&gt;简短引言&lt;/em&gt;"});
        assert_eq!(FeedEntry::new(&excerpt).title, "简短引言");
    }
}
