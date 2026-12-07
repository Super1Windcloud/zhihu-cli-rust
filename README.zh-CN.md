# zhihu-cli

[English](README.md) · 简体中文

知乎命令行工具 — 在终端搜索问题、查看回答、发布提问、发布想法、发布文章(图文混合，富文本支持)、浏览热榜

## 功能

- **认证** — 二维码扫码登录（终端渲染）或手动粘贴 Cookie 登录（不支持从浏览器自动获取 Cookie）
- **搜索** — 按关键词搜索问题、回答、文章
- **热榜** — 查看知乎热榜及热门回答
- **问题** — 查看问题详情及回答
- **回答** — 查看回答详情及评论（支持 `--comments` 显示评论，`--limit` 控制数量，默认全部）
- **发布** — 发布提问、发布想法、发布文章（图文混合，富文本支持）
- **用户** — 查看用户资料、回答、文章、关注/粉丝
- **推荐** — 获取首页推荐内容（`feed` 显示列表，`feeds` 显示内容+评论）
- **话题** — 查看话题详情及热门问题
- **互动** — 赞同/取消赞同回答，关注/取消关注问题
- **收藏** — 查看收藏夹列表
- **通知** — 查看通知消息
- **JSON 输出** — 数据查询命令支持 `--json`，`feeds` 用于终端阅读

## 命令一览

| 分类       | 命令                                     | 说明                           |
|------------|------------------------------------------|--------------------------------|
| Auth       | login, logout, status, whoami            | 登录、退出、状态检查、查看资料 |
| Read       | search, hot, question, answers, answer   | 搜索、热榜、问题详情、回答列表及详情 |
| Users      | user, user-answers, user-articles        | 查看资料、回答列表、文章列表   |
| Social     | followers, following                     | 查看粉丝、关注列表             |
| Feed       | feed, feeds, topic                      | 推荐 Feed、推荐+评论、话题详情 |
| Interact   | vote, follow-question                    | 赞同回答、关注问题             |
| Create     | ask, pin, article                        | 发布提问、发布想法、发布文章（图文混合，富文本支持）     |
| Delete     | delete-question, delete-pin, delete-article | 删除自己的提问、想法、文章（需确认，可 -y 跳过） |
| Other      | collections, notifications               | 收藏夹、通知                   |

## 安装

从仓库根目录安装需要 Rust 1.88 或更新版本。安装后可直接运行 `zhihu`。

```bash
cargo install --path rust/app --locked
zhihu --version
```

`zhihu` 是独立二进制，可直接读取已有的 `~/.zhihu-cli/cookies.json`。

## AI Agent Skill

仓库内的 [AI Agent Skill](skill/SKILL.md) 提供 `zhihu` 的安装说明、命令速查和二维码登录流程。

执行 `zhihu login --qrcode` 时，二维码会保存为 **`~/.zhihu-cli/login_qrcode.png`**（Windows 为 `%USERPROFILE%\.zhihu-cli\login_qrcode.png`）。Agent 可读取该图片并发送给用户，由用户在知乎 App 中扫码完成登录。

## 使用

### 登录

仅支持两种方式：**二维码扫码** 或 **手动粘贴 Cookie**。

```bash
# 二维码扫码登录（推荐）；二维码会保存为 ~/.zhihu-cli/login_qrcode.png，供 AI Agent 发送给用户扫码
zhihu login --qrcode

# 手动粘贴 Cookie（至少包含 z_c0、_xsrf、d_c0）
zhihu login --cookie "z_c0=xxx; _xsrf=yyy; d_c0=zzz"

# 检查登录状态
zhihu status

# 查看个人资料
zhihu whoami
zhihu whoami --json

# 退出登录
zhihu logout
```

### 搜索

```bash
zhihu search "Python 学习"
zhihu search "机器学习" --type topic
zhihu search "张三" --type people
zhihu search "Python" --json
```

### 热榜

```bash
zhihu hot                          # 50 条热榜，每条展示 3 条回答
zhihu hot -l 10                    # 10 条热榜
zhihu hot -a 5                     # 每条 5 条回答
zhihu hot -a 0                     # 仅标题，不带回答
zhihu hot --json
```

### 问题

```bash
# 查看问题详情
zhihu question <question_id>

# 查看回答列表
zhihu answers <question_id>

# 限制回答数量
zhihu answers <question_id> --limit 10
```

### 回答

```bash
# 查看回答详情
zhihu answer <answer_id>

# 包含评论（默认显示全部）
zhihu answer <answer_id> --comments
zhihu answer <answer_id> -c

# 限制评论数量
zhihu answer <answer_id> -c -l 5
```

### 用户

```bash
# 查看用户资料（使用 URL Token）
zhihu user <url_token>

# 查看用户回答
zhihu user-answers <url_token>
zhihu user-answers <url_token> --limit 10

# 查看用户文章
zhihu user-articles <url_token>

# 粉丝 / 关注
zhihu followers <url_token>
zhihu following <url_token>
```

### 推荐 & 话题

```bash
# 推荐列表（仅 ID、类型、标题、作者）
zhihu feed
zhihu feed --limit 5

# 推荐 + 回答内容 + 评论
zhihu feeds
zhihu feeds -l 3          # 3 条推荐
zhihu feeds -c 5          # 每条 5 条评论
zhihu feeds -c 0          # 仅推荐内容，不带评论

# 话题
zhihu topic <topic_id>
```

### 互动

```bash
# 赞同 / 取消赞同
zhihu vote <answer_id>
zhihu vote <answer_id> --neutral

# 关注 / 取消关注问题
zhihu follow-question <question_id>
zhihu follow-question <question_id> --unfollow
```

### 创作

发布提问、想法、文章时，**描述/正文均支持 HTML 富文本**（如 `<p>`、`<strong>`、`<a>` 等）。

```bash
# 发布提问
zhihu ask "如何学习 Python？"
zhihu ask "什么是机器学习？" -d "请详细解释" -t 19550517 -t 19551275

# 发布想法（标题 + 可选正文，正文可用 HTML）
zhihu pin "今天天气真好！"
zhihu pin "标题" -c "想法正文内容"

# 发布文章
zhihu article "文章标题" "文章内容"
zhihu article "标题" "内容" -t 19550517

# 带图片发布（-i 可重复使用以添加多张图片）
zhihu ask "求推荐" -d "详情" -i photo.jpg
zhihu pin "标题" -c "正文" -i image1.jpg -i image2.jpg
zhihu article "标题" "内容" -i cover.jpg

# 删除自己发布的内容（会提示确认，加 -y 跳过确认）
zhihu delete-question <问题ID>
zhihu delete-pin <想法ID>
zhihu delete-article <文章ID>
zhihu delete-question 12345678 -y
```

### 其他

```bash
zhihu collections
zhihu notifications
zhihu --version
zhihu -v search "Python"   # 调试日志
zhihu --help
```

## 后续开发

- [ ] 发布回答
- [ ] 发布评论
- [ ] 发布视频

## 架构

```
rust/app/src/
├── cli.rs             # Clap 命令和参数
├── auth.rs            # Cookie 管理和扫码登录
├── client.rs          # HTTPS 请求和响应处理
├── client/publish.rs  # 图文上传和发布流程
├── display.rs         # 终端输出和 JSON 序列化
└── content.rs、user.rs、interact.rs  # 子命令实现
```

## 工作原理

1. **认证** — 通过 `zhihu login --qrcode`（二维码扫码）或 `zhihu login --cookie "z_c0=...; _xsrf=...; d_c0=..."`（手动粘贴 Cookie）完成登录，登录态保存于 `~/.zhihu-cli/cookies.json`。
2. **登录态校验** — 扫码流程通过 `/api/v4/me` 校验会话。手动保存 Cookie 后可用 `zhihu whoami` 校验。
3. **数据获取** — 使用 reqwest 通过知乎 API 获取结构化 JSON 数据。
4. **CLI 展示** — 使用终端表格或 `--json` 输出数据。

## 注意事项

- Cookie 存储在 `~/.zhihu-cli/cookies.json`，Unix 文件权限为 `0600`
- `zhihu status` 只检查本地已保存的 cookie，不发起网络请求
- `zhihu login --cookie` 要求 Cookie 至少包含 `z_c0`、`_xsrf`、`d_c0`
- 用户查询使用 URL Token（即知乎个人主页的路径部分，如 `zhihu.com/people/xxx` 中的 `xxx`）
- 二维码登录使用知乎官方 API，无需安装 Playwright

## 网络安全设计

本工具在设计与实现上遵循以下安全原则，以降低凭证与隐私风险：

- **凭证仅存本地** — 登录态（Cookie）写入用户本机 `~/.zhihu-cli/cookies.json`，Unix 文件权限为 `0600`。程序仅向知乎发送 Cookie 用于身份认证。

- **全程 HTTPS** — 与知乎的通信使用 HTTPS。图片上传使用单独的临时上传凭证。

- **无密码落地** — 登录通过知乎 App 扫码或手动提供 Cookie，命令行无需输入账号密码。

- **最小请求范围** — 每条命令仅发送完成自身操作所需的请求。

- **可审计与可复现** — Rust 依赖在 `rust/app/Cargo.toml` 中声明，`Cargo.lock` 记录构建版本。

建议仅在可信环境中使用本工具，并妥善保管本地 Cookie 文件；通过 `zhihu logout` 可清除本地保存的登录态。

## 本地验证

```bash
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

测试使用隔离的配置目录和本地模拟服务。覆盖范围见 [验证说明](rust/PORTING.md)。

## License

[Apache License 2.0](LICENSE)
