use std::path::PathBuf;
use std::sync::LazyLock;

use anyhow::Result;
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use regex::Regex;

use crate::interact::DeleteKind;
use crate::{auth, content, interact, user};

#[derive(Parser)]
#[command(
    name = "zhihu",
    version,
    about = "zhihu-cli — Zhihu from your terminal.",
    disable_help_subcommand = true
)]
pub(crate) struct Cli {
    /// Enable debug logging.
    #[arg(short, long)]
    pub(crate) verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct JsonOutput {
    /// Output raw JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct ListOptions {
    /// Maximum number of items.
    #[arg(short, long, default_value = "10", allow_hyphen_values = true)]
    limit: String,
    #[command(flatten)]
    output: JsonOutput,
}

#[derive(Args)]
struct ExpandedAnswers {
    /// Answers per question (0=hide).
    #[arg(short, long, default_value = "3", allow_hyphen_values = true)]
    answers: String,
    #[command(flatten)]
    output: JsonOutput,
}

#[derive(Args)]
struct DeleteOptions {
    id: String,
    /// Skip confirmation.
    #[arg(short, long)]
    yes: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Authenticate with Zhihu.
    Login {
        /// Use QR code to login.
        #[arg(long)]
        qrcode: bool,
        /// Provide cookie string directly.
        #[arg(long)]
        cookie: Option<String>,
    },
    /// Clear saved credentials.
    Logout,
    /// Check saved authentication and restore missing cookies.
    Status,
    /// Show current user profile.
    Whoami(JsonOutput),
    /// Search Zhihu content.
    Search {
        query: String,
        /// Search scope.
        #[arg(short = 't', long = "type", default_value = "general")]
        search_type: String,
        /// Maximum number of results.
        #[arg(short, long, default_value = "10", allow_hyphen_values = true)]
        limit: String,
        #[command(flatten)]
        expanded: ExpandedAnswers,
    },
    /// Show the Zhihu hot list.
    Hot {
        /// Number of hot questions.
        #[arg(short, long, default_value = "50", allow_hyphen_values = true)]
        limit: String,
        #[command(flatten)]
        expanded: ExpandedAnswers,
    },
    /// View question details.
    Question {
        #[arg(value_parser = decimal)]
        question_id: String,
        #[command(flatten)]
        output: JsonOutput,
    },
    /// List answers for a question.
    Answers {
        #[arg(value_parser = decimal)]
        question_id: String,
        /// Number of answers.
        #[arg(short, long, default_value = "5", allow_hyphen_values = true)]
        limit: String,
        /// Sort order.
        #[arg(long, default_value = "default")]
        sort: String,
        #[command(flatten)]
        output: JsonOutput,
    },
    /// View answer details.
    Answer {
        #[arg(value_parser = decimal)]
        answer_id: String,
        /// Show comments.
        #[arg(short, long)]
        comments: bool,
        /// Number of comments (0=all).
        #[arg(short, long, default_value = "0", allow_hyphen_values = true)]
        limit: String,
        #[command(flatten)]
        output: JsonOutput,
    },
    /// Show the recommended feed.
    Feed(ListOptions),
    /// Show recommended content with comments.
    Feeds {
        /// Number of feed items.
        #[arg(short, long, default_value = "6", allow_hyphen_values = true)]
        limit: String,
        /// Comments per item (0=hide).
        #[arg(short, long, default_value = "10", allow_hyphen_values = true)]
        comment_limit: String,
    },
    /// View topic details and hot questions.
    Topic {
        #[arg(value_parser = decimal)]
        topic_id: String,
        #[command(flatten)]
        output: JsonOutput,
    },
    /// View a user profile.
    User {
        url_token: String,
        #[command(flatten)]
        output: JsonOutput,
    },
    /// List a user's answers.
    UserAnswers {
        url_token: String,
        #[command(flatten)]
        options: ListOptions,
    },
    /// List a user's articles.
    UserArticles {
        url_token: String,
        #[command(flatten)]
        options: ListOptions,
    },
    /// List a user's followers.
    Followers {
        url_token: String,
        #[command(flatten)]
        options: ListOptions,
    },
    /// List users followed by a user.
    Following {
        url_token: String,
        #[command(flatten)]
        options: ListOptions,
    },
    /// Vote on an answer.
    Vote {
        #[arg(value_parser = decimal)]
        answer_id: String,
        /// Upvote (default).
        #[arg(long, overrides_with = "neutral")]
        up: bool,
        /// Cancel vote.
        #[arg(long, overrides_with = "up")]
        neutral: bool,
    },
    /// Follow or unfollow a question.
    FollowQuestion {
        #[arg(value_parser = decimal)]
        question_id: String,
        /// Unfollow instead.
        #[arg(long)]
        unfollow: bool,
    },
    /// Post a new question (发布提问).
    Ask {
        title: String,
        /// Question description.
        #[arg(short, long, default_value = "")]
        detail: String,
        /// Topic ID (repeatable).
        #[arg(short, long = "topic")]
        topics: Vec<String>,
        /// Image file path (repeatable).
        #[arg(short, long = "image")]
        images: Vec<PathBuf>,
    },
    /// Write a new pin (发布想法).
    Pin {
        title: String,
        /// Pin body content (optional).
        #[arg(short, long, default_value = "")]
        content: String,
        /// Image file path (repeatable).
        #[arg(short, long = "image")]
        images: Vec<PathBuf>,
    },
    /// Publish a new article (发布文章).
    Article {
        title: String,
        content: String,
        /// Topic ID (repeatable).
        #[arg(short, long = "topic")]
        topics: Vec<String>,
        /// Image file path (repeatable).
        #[arg(short, long = "image")]
        images: Vec<PathBuf>,
    },
    /// Delete your own question.
    DeleteQuestion(DeleteOptions),
    /// Delete your own pin.
    DeletePin(DeleteOptions),
    /// Delete your own article.
    DeleteArticle(DeleteOptions),
    /// List your collections.
    Collections(ListOptions),
    /// Show recent notifications.
    Notifications {
        /// Pagination offset (from paging.next).
        #[arg(long, default_value = "0", allow_hyphen_values = true)]
        offset: String,
        #[command(flatten)]
        options: ListOptions,
    },
}

impl Command {
    fn validate_options(&mut self) -> Result<(), clap::Error> {
        match self {
            Self::Search {
                search_type,
                limit,
                expanded,
                ..
            } => {
                validate_choice(search_type, "--type", &["general", "people", "topic"])?;
                normalize_decimal(limit, "--limit")?;
                normalize_decimal(&mut expanded.answers, "--answers")
            }
            Self::Hot { limit, expanded } => {
                normalize_decimal(limit, "--limit")?;
                normalize_decimal(&mut expanded.answers, "--answers")
            }
            Self::Answers { limit, sort, .. } => {
                validate_choice(sort, "--sort", &["default", "created"])?;
                normalize_decimal(limit, "--limit")
            }
            Self::Answer { limit, .. } => normalize_decimal(limit, "--limit"),
            Self::Feeds {
                limit,
                comment_limit,
            } => {
                normalize_decimal(limit, "--limit")?;
                normalize_decimal(comment_limit, "--comment-limit")
            }
            Self::Feed(options)
            | Self::UserAnswers { options, .. }
            | Self::UserArticles { options, .. }
            | Self::Followers { options, .. }
            | Self::Following { options, .. }
            | Self::Collections(options) => normalize_decimal(&mut options.limit, "--limit"),
            Self::Notifications { offset, options } => {
                normalize_decimal(offset, "--offset")?;
                normalize_decimal(&mut options.limit, "--limit")
            }
            _ => Ok(()),
        }
    }
}

fn normalize_decimal(value: &mut String, option: &str) -> Result<(), clap::Error> {
    *value = decimal(value).map_err(|error| invalid_option(option, error))?;
    Ok(())
}

fn validate_choice(value: &str, option: &str, choices: &[&str]) -> Result<(), clap::Error> {
    if !choices.contains(&value) {
        return Err(invalid_option(
            option,
            &format!("expected one of {}", choices.join(", ")),
        ));
    }
    Ok(())
}

fn invalid_option(option: &str, reason: &str) -> clap::Error {
    clap::Error::raw(
        clap::error::ErrorKind::ValueValidation,
        format!("{option}: {reason}"),
    )
}

impl Cli {
    pub(crate) fn parse_args() -> Result<Self, clap::Error> {
        let mut matches = Self::command()
            .args_override_self(true)
            .mut_subcommands(|command| command.args_override_self(true))
            .try_get_matches()?;
        let mut cli = Self::from_arg_matches_mut(&mut matches)?;
        cli.command.validate_options()?;
        Ok(cli)
    }

    pub(crate) fn run(self) -> Result<()> {
        match self.command {
            Command::Login { qrcode, cookie } => auth::login(qrcode, cookie.as_deref()),
            Command::Logout => auth::logout(),
            Command::Status => auth::status(),
            Command::Whoami(output) => auth::whoami(output.json),
            Command::Search {
                query,
                search_type,
                limit,
                expanded,
            } => content::search(
                &query,
                &search_type,
                &limit,
                &expanded.answers,
                expanded.output.json,
            ),
            Command::Hot { limit, expanded } => {
                content::hot(&limit, &expanded.answers, expanded.output.json)
            }
            Command::Question {
                question_id,
                output,
            } => content::question(&question_id, output.json),
            Command::Answers {
                question_id,
                limit,
                sort,
                output,
            } => content::answers(&question_id, &limit, output.json, &sort),
            Command::Answer {
                answer_id,
                comments,
                limit,
                output,
            } => content::answer(&answer_id, output.json, comments, &limit),
            Command::Feed(options) => content::feed(&options.limit, options.output.json),
            Command::Feeds {
                limit,
                comment_limit,
            } => content::feeds(&limit, &comment_limit),
            Command::Topic { topic_id, output } => content::topic(&topic_id, output.json),
            Command::User { url_token, output } => user::user(&url_token, output.json),
            Command::UserAnswers { url_token, options } => {
                user::user_answers(&url_token, &options.limit, options.output.json)
            }
            Command::UserArticles { url_token, options } => {
                user::user_articles(&url_token, &options.limit, options.output.json)
            }
            Command::Followers { url_token, options } => {
                user::followers(&url_token, &options.limit, options.output.json)
            }
            Command::Following { url_token, options } => {
                user::following(&url_token, &options.limit, options.output.json)
            }
            Command::Vote {
                answer_id, neutral, ..
            } => interact::vote(&answer_id, neutral),
            Command::FollowQuestion {
                question_id,
                unfollow,
            } => interact::follow_question(&question_id, unfollow),
            Command::Ask {
                title,
                detail,
                topics,
                images,
            } => interact::ask(&title, &detail, &topics, &images),
            Command::Pin {
                title,
                content,
                images,
            } => interact::pin(&title, &content, &images),
            Command::Article {
                title,
                content,
                topics,
                images,
            } => interact::article(&title, &content, &topics, &images),
            Command::DeleteQuestion(options) => {
                interact::delete(DeleteKind::Question, &options.id, options.yes)
            }
            Command::DeletePin(options) => {
                interact::delete(DeleteKind::Pin, &options.id, options.yes)
            }
            Command::DeleteArticle(options) => {
                interact::delete(DeleteKind::Article, &options.id, options.yes)
            }
            Command::Collections(options) => {
                interact::collections(&options.limit, options.output.json)
            }
            Command::Notifications { offset, options } => {
                interact::notifications(&options.limit, &offset, options.output.json)
            }
        }
    }
}

// Click converts arguments using Python's int(), including Unicode decimal digits.
fn decimal(value: &str) -> Result<String, &'static str> {
    const INVALID: &str = "expected a decimal integer";
    let signed = value.trim();
    let digits = signed.strip_prefix(['+', '-']).unwrap_or(signed);
    let mut normalized = String::new();
    for part in digits.split('_') {
        if part.is_empty() {
            return Err(INVALID);
        }
        for digit in part.chars() {
            normalized.push(decimal_digit(digit).ok_or(INVALID)?);
        }
    }
    if normalized.len() > 4300 {
        return Err(INVALID);
    }
    let digits = normalized.trim_start_matches('0');
    Ok(match (signed.starts_with('-'), digits) {
        (_, "") => "0".to_owned(),
        (true, digits) => format!("-{digits}"),
        (false, digits) => digits.to_owned(),
    })
}

fn decimal_digit(digit: char) -> Option<char> {
    static DECIMAL_DIGIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\p{Nd}$").expect("valid decimal digit pattern"));
    if digit.is_ascii_digit() {
        return Some(digit);
    }
    let is_decimal = |digit: char| DECIMAL_DIGIT.is_match(digit.encode_utf8(&mut [0; 4]));
    if digit.is_ascii() || !is_decimal(digit) {
        return None;
    }
    // Unicode assigns decimal digits in consecutive sets of ten, starting at zero.
    let start = (0..u32::from(digit))
        .rev()
        .find(|&code| !char::from_u32(code).is_some_and(is_decimal))?
        + 1;
    char::from_digit((u32::from(digit) - start) % 10, 10)
}
