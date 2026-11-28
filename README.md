# dv-notion

自部署笔记项目，前后端在同一个 Git 仓库中管理。

## 目录

- `frontend/`：Vue 前端，负责页面、编辑器和键盘操作。
- `backend/`：Rust 后端，负责接口和笔记存储。

## 技术规划

Vue + TypeScript、Rust + Axum、SQLite。

当前仅初始化目录，应用脚手架待创建。

## GitHub Codespaces

仓库包含 `.devcontainer/` 开发环境配置，提供 Rust、Cargo、Node.js LTS、npm、SQLite 和 Vue / Rust 编辑器扩展。

1. 将配置提交并推送到 GitHub。
2. 在仓库页面选择 **Code → Codespaces → Create codespace on main**（其他分支可先切换分支）。
3. 等待容器构建完成，在终端运行 `node --version`、`cargo --version` 和 `sqlite3 --version` 检查工具。

预留端口为前端 `5173`、后端 `3000`。后续创建应用时，开发服务应监听 `0.0.0.0` 并使用对应端口；使用其他端口时同步修改 `.devcontainer/devcontainer.json`。

当前尚无应用脚手架，容器只准备开发工具，不自动安装项目依赖或启动服务。修改配置后，已有 Codespace 需要执行 **Codespaces: Rebuild Container**。
