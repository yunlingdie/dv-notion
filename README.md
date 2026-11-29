# dv-notion

自部署笔记项目，前后端在同一个 Git 仓库中管理。

## 目录

- `frontend/`：Vue 前端，负责页面、编辑器和键盘操作。
- `backend/`：Rust 后端，负责接口和笔记存储。

## 技术规划

Vue + TypeScript、Rust + Axum、SQLite。

当前已搭建最小登录流程，尚未实现笔记编辑和管理后台。

## GitHub Codespaces

仓库包含 `.devcontainer/` 开发环境配置，提供 Rust、Cargo、Node.js LTS、npm、SQLite 和 Vue / Rust 编辑器扩展。

1. 将配置提交并推送到 GitHub。
2. 在仓库页面选择 **Code → Codespaces**，从包含开发容器配置的 `develop` 分支创建（已有 Codespace 不必新建）。
3. 等待容器构建完成，在终端运行 `node --version`、`cargo --version` 和 `sqlite3 --version` 检查工具。

前端使用 `5173`，通过开发代理访问默认监听 `127.0.0.1:3000` 的后端。请勿公开端口。

容器只准备开发工具，不自动安装项目依赖或启动服务。修改配置后，已有 Codespace 需要执行 **Codespaces: Rebuild Container**。

## 开发环境登录

只允许部署者预先配置的一个邮箱账号登录，不开放注册，也不会发送验证邮件。请保留 Codespaces 的前端端口为私有；勿把当前开发服务器直接用于公网部署。

在 `backend/.env` 填写 `DV_NOTION_EMAIL` 和现有配置项 `DV_NOTION_SESSION_DB`（私有 SQLite 文件的绝对路径，父目录须存在）。如果文件不存在，可在 `backend/` 下执行 `test -e .env || (umask 077; cp .env.example .env)`。然后在 `backend/` 下运行：

```sh
cargo run -- create-account
```

命令生成随机密码，将其作为 `initial_password_generated` 事件的 `initial_password` 字段直接追加到项目运行日志，同时记录 `account` 邮箱，不再创建独立密码文件。命令只在终端显示日志路径。账号邮箱和 Argon2id 密码哈希写入同一个 SQLite 文件的 `dv_notion_account` 表，密码明文不写入数据库，也不会覆盖已有账号。密码日志同步落盘后才提交账号；若 SQLite 未能确认创建成功，请保留该日志并核对数据库账号状态。

在 `backend/.env` 可选设置 `DV_NOTION_LOG_DIR`。留空时，默认是后端**启动目录**下的 `logs/`，从 `backend/` 启动即 `backend/logs/`，与二进制放置位置无关；自定义可用绝对路径，或相对程序启动目录的路径。账号初始化时父目录须存在，目录及父路径不能是符号链接，日志目录须仅允许当前用户访问（`0700`）；包含初始密码的日志文件权限设置为 `0600`。初始密码遵循 `DV_NOTION_LOG_ROTATION` 的轮转文件命名规则，与运行事件写入同一日志。

旧版遗留的 `initial-password.txt` 会在下次正常启动时校验是否与当前账号的密码哈希匹配，匹配后同步迁入项目日志并删除旧文件；迁移不修改账号或密码。校验或日志写入失败时保留旧文件并报告错误。

初始化后在 `backend/` 运行 `cargo run`。不必在 `.env` 填写密码或哈希；`.env` 中已存在的旧版 `DV_NOTION_PASSWORD_HASH` 仅在数据库没有账号时兼容使用。

后端只读取启动目录下的 `.env` 配置，发布后的二进制也从放有 `.env` 的目录启动。系统环境变量不会覆盖或补充配置；文件中的 `$NAME`、`${NAME}` 按字面值读取，不展开变量，路径请填写实际路径。缺少 `.env`、文件不可读或格式错误时启动失败；可选配置缺失或留空时仍使用各自默认值。修改后需重启后端。不要提交实际的 `.env`、账号数据或初始密码。

在 `.env` 中可配置监听地址和端口，缺失或留空时分别使用 `127.0.0.1` 和 `3000`：

```dotenv
DV_NOTION_HOST='127.0.0.1'
DV_NOTION_PORT=3000
```

`DV_NOTION_HOST` 接受 IPv4 或不带方括号的 IPv6 地址（例如 `::1`），不接受域名或带端口的地址。`DV_NOTION_PORT` 必须为 `1`–`65535` 的整数；无效配置会阻止服务启动。前端开发代理在 `frontend/vite.config.ts` 中默认指向 `http://127.0.0.1:3000`，更换后端地址或端口后需同步修改代理目标并重启前端；使用 IPv6 代理目标时写成 `http://[::1]:端口`。

登录 Cookie 默认要求 HTTPS，适用于 Codespaces 的 HTTPS 转发地址。仅在本机回环地址做明文 HTTP 测试时，可在 `.env` 中设置 `DV_NOTION_INSECURE_LOCAL_HTTP=1`。

在另一个终端从仓库根目录启动前端：

```sh
cd frontend
npm ci
npm run dev
```

通过端口 `5173` 打开页面。希望只看页面而不连接后端时，可用 `VITE_DV_NOTION_PREVIEW=1 npm run dev`。后端测试用 `cd backend && cargo test` 运行。

## 后端运行日志

普通后端启动使用 `tracing`、`tracing-subscriber` 和 `tracing-appender`，在 `DV_NOTION_LOG_DIR` 写入 JSON 行日志，默认文件名为 `dv-notion.YYYY-MM-DD.jsonl`，按 UTC 日期每天轮转。目录位置的解析规则与账号初始化相同：留空时使用启动目录下的 `logs/`，显式相对路径同样以启动目录为准，显式绝对路径保持原位置。`create-account` 将初始密码同步写入同一运行日志；`hash-password` 保持独立终端输出，不初始化运行日志。

通过 `.env` 中的 `DV_NOTION_LOG_ROTATION` 设置轮转周期，缺失或留空时默认 `daily`，取值不区分大小写；无效值会阻止服务启动。各周期均按 UTC 日历边界切换文件，首次跨过边界的日志触发轮转：

| 配置值 | 周期 | 文件名 |
| --- | --- | --- |
| `minutely` | 每分钟 | `dv-notion.YYYY-MM-DD-HH-MM.jsonl` |
| `hourly` | 每小时 | `dv-notion.YYYY-MM-DD-HH.jsonl` |
| `daily` | 每天 | `dv-notion.YYYY-MM-DD.jsonl` |
| `weekly` | 每周日 00:00 UTC | `dv-notion.YYYY-MM-DD.jsonl`（该周周日日期） |
| `never` | 不轮转，持续追加 | `dv-notion.jsonl` |

运行事件与初始密码使用相同轮转设置，此配置不会自动清理旧日志。

在 `.env` 中配置 `DV_NOTION_LOG_LEVEL`，支持 `trace`、`debug`、`info`、`warn`、`error`、`off`，留空默认 `info`。普通运行日志仅记录应用明确允许的事件，依赖库日志不会因调高级别而启用；`RUST_LOG` 不控制此日志。默认记录启动、监听成功、关停和失败事件，`debug` 还记录账号加载完成，但不记录账号内容。失败事件不附带原始错误或配置值。

初始密码事件是明确的例外：账号初始化和旧密码文件迁移时始终同步写入，不受 `DV_NOTION_LOG_LEVEL` 过滤，即使设为 `off` 也会记录，避免丢失唯一的初始密码。普通启动不会重新输出密码；登录请求里的密码、密码哈希、Cookie、认证头、会话 ID、请求体及 `.env` 内容不会进入运行日志。Ctrl-C 和 SIGTERM 会触发正常关停，等待进行中的请求结束，再刷新非阻塞日志队列。日志初始化前的配置或文件错误只能通过终端报告；强制杀进程或断电无法保证队列已刷新。
