# Rust 验证说明

| 测试位置 | 验证范围 |
| --- | --- |
| `app/tests/cli.rs` | 命令帮助、参数错误、删除确认、无会话分支和 Cookie 文件。 |
| `app/src/auth.rs`、`app/src/auth/qrcode.rs` | Cookie 解析、磁盘格式、Unix 权限、二维码渲染和本地 HTTP 轮询。 |
| `app/src/client/tests.rs`、`app/src/client/publish.rs` | 查询参数、热榜回退、互动状态码、草稿发布、图片注册和轮询以及 OSS 签名。 |
| `app/src/content.rs`、`app/src/display.rs` | 评论分页、Feed 标题回退、HTML 转文本和计数格式。 |

## 兼容边界

- `status` 按文档只读取本地 Cookie。缺少必填 Cookie 时，其他需要会话的命令仍会尝试恢复。显式扫码校验失败时会保留已有会话。
- 图片尺寸由 Rust 图像解码器读取。当前支持 BMP、GIF、ICO、JPEG、PNG、TIFF、WebP，无法读取尺寸时沿用 `0 × 0` 的回退。
- `vote` 和 `follow-question` 在底层请求返回 `false` 时也会打印成功提示。

## 验证结果

- macOS arm64 Release 安装验证通过。Cargo 测试 25 项通过，格式和严格 Clippy 检查通过。
- 真实知乎账号扫码、线上查询和写入、实际 OSS 上传及其他平台运行仍待验收。
