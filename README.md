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

前端使用 `5173`，通过开发代理访问仅监听 `127.0.0.1:3000` 的后端。请勿公开端口。

容器只准备开发工具，不自动安装项目依赖或启动服务。修改配置后，已有 Codespace 需要执行 **Codespaces: Rebuild Container**。

## 开发环境登录

只允许部署者预先配置的一个邮箱账号登录，不开放注册，也不会发送验证邮件。请保留 Codespaces 的前端端口为私有；勿把当前开发服务器直接用于公网部署。

在 `backend/.env` 填写 `DV_NOTION_EMAIL` 和现有配置项 `DV_NOTION_SESSION_DB`（私有 SQLite 文件的绝对路径，父目录须存在）。如果文件不存在，可在 `backend/` 下执行 `test -e .env || (umask 077; cp .env.example .env)`。然后在 `backend/` 下运行：

```sh
cargo run -- create-account
```

命令生成随机密码，只写到日志目录下仅当前用户可读的 `initial-password.txt`。把密码存入密码管理器后删除此文件。账号邮箱和 Argon2id 密码哈希写入同一个 SQLite 文件的 `dv_notion_account` 表，明文不会写入数据库或终端，也不会覆盖已有账号。若 SQLite 未能确认创建成功，请先核对数据库里是否已有该账号，再决定是否删除残留的初始密码文件。

在 `backend/.env` 可选设置 `DV_NOTION_LOG_DIR`。留空时，默认是后端**启动目录**下的 `logs/`（从 `/workspaces/dv-notion/backend` 启动即 `/workspaces/dv-notion/backend/logs/`），与二进制放置位置无关；自定义可用绝对路径，或相对程序启动目录的路径。父目录须存在，目录及父路径不能是符号链接，日志目录不能允许其他用户写入。程序会创建日志目录，并直接在其中写入权限为 `0600` 的独立私有文件，不混入常规运行日志。命令会显示最终文件位置。

初始化后在 `backend/` 运行 `cargo run`。不必在 `.env` 填写密码或哈希；已存在的旧版 `DV_NOTION_PASSWORD_HASH` 仅在数据库没有账号时兼容使用。

发布后的二进制也从放有 `.env` 的目录启动。已经设置的同名环境变量优先；没有 `.env` 时也可直接使用环境变量。不要提交实际的 `.env`、账号数据或初始密码。

登录 Cookie 默认要求 HTTPS，适用于 Codespaces 的 HTTPS 转发地址。仅在本机回环地址做明文 HTTP 测试时，可设环境变量 `DV_NOTION_INSECURE_LOCAL_HTTP=1`。

在另一个终端从仓库根目录启动前端：

```sh
cd frontend
npm ci
npm run dev
```

通过端口 `5173` 打开页面。希望只看页面而不连接后端时，可用 `VITE_DV_NOTION_PREVIEW=1 npm run dev`。后端测试用 `cd backend && cargo test` 运行。

## 后端运行日志

普通后端启动使用 `tracing`、`tracing-subscriber` 和 `tracing-appender`，在 `DV_NOTION_LOG_DIR` 写入 JSON 行日志 `dv-notion.YYYY-MM-DD.jsonl`，按 UTC 日期每天轮转。目录位置的解析规则与账号初始化相同：留空时使用启动目录下的 `logs/`，显式相对路径同样以启动目录为准，显式绝对路径保持原位置。运行日志与 `initial-password.txt` 是独立文件；`create-account` 和 `hash-password` 不初始化运行日志。

在 `.env` 或环境变量中配置 `DV_NOTION_LOG_LEVEL`，支持 `trace`、`debug`、`info`、`warn`、`error`、`off`，留空默认 `info`。仅记录应用明确允许的安全事件，依赖库日志不会因调高级别而启用；`RUST_LOG` 不控制此日志。默认记录启动、监听成功、关停和失败事件，`debug` 还记录账号加载完成，但不记录账号内容。失败事件不附带原始错误或配置值。

密码、密码哈希、Cookie、认证头、会话 ID、请求体及 `.env` 内容不进入运行日志。Ctrl-C 和 SIGTERM 会触发正常关停，等待进行中的请求结束，再刷新非阻塞日志队列。日志初始化前的配置或文件错误只能通过终端报告；强制杀进程或断电无法保证队列已刷新。
