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

在后端终端，生成密码哈希并启动服务：

```sh
cd backend
install -d -m 700 "$HOME/.local/share/dv-notion"
export DV_NOTION_EMAIL='owner@example.test' # 换成你想使用的登录邮箱
export DV_NOTION_SESSION_DB="$HOME/.local/share/dv-notion/sessions.sqlite3"
DV_NOTION_PASSWORD_HASH="$(cargo run --quiet -- hash-password)" &&
  export DV_NOTION_PASSWORD_HASH &&
  cargo run
```

终端会隐藏密码输入。不要把密码、哈希或会话数据库提交到 Git。登录 Cookie 默认要求 HTTPS，适用于 Codespaces 的 HTTPS 转发地址。仅在本机回环地址做明文 HTTP 测试时，可显式设置 `DV_NOTION_INSECURE_LOCAL_HTTP=1`。

在另一个终端从仓库根目录启动前端：

```sh
cd frontend
npm ci
npm run dev
```

通过端口 `5173` 打开页面。希望只看页面而不连接后端时，可用 `VITE_DV_NOTION_PREVIEW=1 npm run dev`。后端测试用 `cd backend && cargo test` 运行。
