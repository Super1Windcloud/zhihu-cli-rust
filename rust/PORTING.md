# Python 0.2.4 迁移验证

行为基线为 Python 上游提交 [`8e32b99`](https://github.com/BAIGUANGMEI/zhihu-cli/commit/8e32b99e1883eaa0842653993618937a262817b6)。

| 测试位置 | 验证范围 |
| --- | --- |
| `app/tests/cli.rs` | 命令帮助、参数错误、删除确认、无会话分支和 Cookie 文件。 |
| `app/src/auth.rs`、`app/src/auth/qrcode.rs` | Cookie 解析、磁盘格式、Unix 权限、二维码渲染和本地 HTTP 轮询。 |
| `app/src/client/tests.rs`、`app/src/client/publish.rs` | 查询参数、热榜回退、互动状态码、草稿发布、图片注册和轮询以及 OSS 签名。 |
| `app/src/content.rs`、`app/src/display.rs` | 评论分页、Feed 标题回退、HTML 转文本和计数格式。 |

## 兼容边界

- `status` 在存在 `z_c0` 但缺少 `_xsrf` 或 `d_c0` 时访问知乎首页，恢复成功后写回 Cookie。扫码轮询会重试 HTTP 错误，收到确认后结束轮询。缺少 `z_c0` 时再请求一次个人资料以补齐会话。新会话校验明确失败时清除本地会话。
- 重复传入单值选项时，以最后一次传值为准。十进制 ID、分页参数和 JSON 大整数保留精度。
- 发布保留 Python 对 API 状态和回包字段的处理。图片尺寸由 Rust 图像解码器和文件头读取。已用 BMP、GIF、ICO、JPEG、PNG、TIFF、WebP、PNM、TGA、DDS、QOI、AVIF、JPEG 2000、PCX、XBM 和 SGI 生成样本验证。无法识别时发送 `0 × 0`。Pillow 的其他旧格式及库间解码差异仍待覆盖。
- `vote` 和 `follow-question` 在底层请求返回 `false` 时会打印成功提示并退出 `0`，与 Python 一致。
- Cookie 文件使用原子写入和 Unix 私有权限。知乎 API 客户端限制重定向目标，OSS 上传禁用重定向。终端帮助、解析错误及表格沿用 Rust 的排版。

## 验证结果

- macOS arm64 上 Cargo 测试 27 项通过，格式和严格 Clippy 检查通过。
- 使用隔离用户目录和本地 HTTPS 模拟服务对拍全部 27 个命令，共 100 个场景。请求方法、路径、参数、JSON 请求体、退出码与 Cookie 文件均一致。对拍忽略生成的发布 trace ID 和二维码渲染，JSON 按解析值比较。96 个场景的比较字段全部一致，另 4 个仅有帮助、参数错误提示和通知表格的排版差异。
- Python 上游测试结果为 178 通过、4 失败，失败断言涉及版本号、单字段 Cookie、热榜标题和图文想法的 `textLength`。
- 真实知乎账号扫码、线上查询和写入、实际 OSS 上传及其他平台运行仍待验收。
