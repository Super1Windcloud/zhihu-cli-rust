# zhihu-cli

English · [简体中文](README.zh-CN.md)

A Rust command-line tool for Zhihu. Search questions, read answers, browse trending questions, and publish questions, pins, and articles with rich text and images.

## Features

- **Authentication** — Scan a QR code in the terminal with the Zhihu app or paste a session cookie.
- **Search** — Find questions, answers, articles, people, and topics.
- **Trending** — Browse the Zhihu hot list and preview answers.
- **Questions and answers** — Read questions, answers, and comments.
- **Publishing** — Post questions, pins, and articles with HTML and images.
- **Profiles** — View user profiles, answers, articles, followers, and following lists.
- **Recommendations** — List recommended items with `feed` or read their content and comments with `feeds`.
- **Topics** — Read topic details and popular questions.
- **Interactions** — Upvote answers, follow questions, or undo either action.
- **Collections and notifications** — List your collections and recent notifications.
- **JSON output** — Use `--json` with data queries. `feeds` is formatted for terminal reading.

## Commands

| Category | Commands | Description |
| --- | --- | --- |
| Authentication | `login`, `logout`, `status`, `whoami` | Sign in, clear credentials, check local login status, and view your profile |
| Reading | `search`, `hot`, `question`, `answers`, `answer` | Search, browse the hot list, and read questions and answers |
| Profiles | `user`, `user-answers`, `user-articles` | View profiles, answers, and articles |
| Social | `followers`, `following` | List followers and accounts a user follows |
| Recommendations and topics | `feed`, `feeds`, `topic` | Browse recommendations and topic details |
| Interactions | `vote`, `follow-question` | Upvote answers and follow questions |
| Publishing | `ask`, `pin`, `article` | Publish questions, pins, and articles |
| Deletion | `delete-question`, `delete-pin`, `delete-article` | Delete your own posts after confirmation. Use `-y` to skip the prompt |
| Other | `collections`, `notifications` | View collections and notifications |

## Installation

Install from the repository root with Rust 1.88 or newer.

```bash
cargo install --path rust/app --locked
zhihu --version
```

`zhihu` is a standalone binary and can read an existing `~/.zhihu-cli/cookies.json`.

## AI Agent Skill

The repository includes installation instructions, a command reference, and a QR login workflow for agents. [AI Agent Skill](skill/SKILL.md)

`zhihu login --qrcode` saves the QR image to `~/.zhihu-cli/login_qrcode.png` on Linux and macOS, or `%USERPROFILE%\.zhihu-cli\login_qrcode.png` on Windows. An agent can share the image with the user to scan in the Zhihu app.

## Usage

### Sign in

Scan a QR code with the Zhihu app or supply a session cookie manually.

```bash
# Scan the QR code with the Zhihu app
zhihu login --qrcode

# Provide a cookie containing z_c0, _xsrf, and d_c0
zhihu login --cookie "z_c0=xxx; _xsrf=yyy; d_c0=zzz"

# Check local login status
zhihu status

# View your profile
zhihu whoami
zhihu whoami --json

# Clear saved credentials
zhihu logout
```

### Search

```bash
zhihu search "learn Python"
zhihu search "machine learning" --type topic
zhihu search "Zhang San" --type people
zhihu search "Python" --json
```

### Hot list

```bash
zhihu hot                          # 50 questions with 3 answers each
zhihu hot -l 10                    # 10 questions
zhihu hot -a 5                     # 5 answers per question
zhihu hot -a 0                     # Hide answers
zhihu hot --json
```

### Questions

```bash
# View question details
zhihu question <question_id>

# List answers
zhihu answers <question_id>
zhihu answers <question_id> --limit 10
```

### Answers and comments

```bash
# Read an answer
zhihu answer <answer_id>

# Show all comments
zhihu answer <answer_id> --comments
zhihu answer <answer_id> -c

# Show up to five comments
zhihu answer <answer_id> -c -l 5
```

### User profiles

```bash
# View a profile by the token in its Zhihu URL
zhihu user <url_token>

# List a user's answers and articles
zhihu user-answers <url_token>
zhihu user-answers <url_token> --limit 10
zhihu user-articles <url_token>

# List followers and accounts the user follows
zhihu followers <url_token>
zhihu following <url_token>
```

### Recommendations and topics

```bash
# List recommended items with their ID, type, title, and author
zhihu feed
zhihu feed --limit 5

# Read recommended content and comments
zhihu feeds
zhihu feeds -l 3          # 3 recommendations
zhihu feeds -c 5          # 5 comments per item
zhihu feeds -c 0          # Hide comments

# View a topic and its popular questions
zhihu topic <topic_id>
```

### Interactions

```bash
# Upvote or cancel an upvote
zhihu vote <answer_id>
zhihu vote <answer_id> --neutral

# Follow or unfollow a question
zhihu follow-question <question_id>
zhihu follow-question <question_id> --unfollow
```

### Publishing

Question descriptions and post bodies support HTML such as `<p>`, `<strong>`, and `<a>`.

```bash
# Ask a question
zhihu ask "How can I learn Python?"
zhihu ask "What is machine learning?" -d "Please explain" -t 19550517 -t 19551275

# Publish a pin with an optional body
zhihu pin "A beautiful day!"
zhihu pin "Title" -c "Pin body"

# Publish an article
zhihu article "Article title" "Article body"
zhihu article "Title" "Body" -t 19550517

# Repeat -i to attach multiple images
zhihu ask "Any recommendations?" -d "Details" -i photo.jpg
zhihu pin "Title" -c "Body" -i image1.jpg -i image2.jpg
zhihu article "Title" "Body" -i cover.jpg

# Delete your own posts. Use -y to skip confirmation
zhihu delete-question <question_id>
zhihu delete-pin <pin_id>
zhihu delete-article <article_id>
zhihu delete-question 12345678 -y
```

### Other commands

```bash
zhihu collections
zhihu notifications
zhihu --version
zhihu -v search "Python"   # Enable debug logging
zhihu --help
```

## Roadmap

- [ ] Publish answers
- [ ] Post comments
- [ ] Publish videos

## Architecture

```text
rust/app/src/
├── cli.rs             # Clap commands and options
├── auth.rs            # Cookie storage and QR login
├── client.rs          # HTTPS requests and response handling
├── client/publish.rs  # Image upload and publishing
├── display.rs         # Terminal output and JSON serialization
└── content.rs, user.rs, interact.rs  # Subcommand implementations
```

## How it works

1. **Authentication** — Scan a QR code or supply a cookie. Session cookies are stored in `~/.zhihu-cli/cookies.json`.
2. **Session verification** — The QR login flow checks the session via `/api/v4/me`. Use `zhihu whoami` to check a manually supplied cookie.
3. **Data retrieval** — The CLI uses reqwest to retrieve structured JSON from Zhihu.
4. **Output** — The CLI formats data for the terminal and can emit raw JSON with `--json`.

## Notes

- Saved cookies have Unix file permissions `0600`.
- `zhihu status` checks the saved cookie locally.
- `zhihu login --cookie` requires `z_c0`, `_xsrf`, and `d_c0`.
- Profile commands use the token at the end of a Zhihu profile URL, such as `xxx` in `zhihu.com/people/xxx`.
- QR login uses the Zhihu API and runs without a browser.

## Network and credential handling

- **Local storage** — The CLI stores session cookies on your machine and sends them to Zhihu for authentication.
- **HTTPS** — Requests to Zhihu use HTTPS. Image uploads use separate temporary upload credentials.
- **Password handling** — Sign-in uses the Zhihu app or session cookies and requires no account password in the CLI.
- **Request scope** — Each command makes the requests needed for its operation.
- **Reproducible builds** — The crate manifest declares dependencies and `Cargo.lock` records the resolved versions.

Use `zhihu logout` to remove the saved session cookie.

## Local verification

```bash
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Tests use isolated configuration directories and local mock services. [Verification coverage (Chinese)](rust/PORTING.md)

## License

[Apache License 2.0](LICENSE)
