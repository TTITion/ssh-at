# SSH-AT（自用）

个人自用的 SSH 配置管理工具，用来集中管理 `~/.ssh/config`、`known_hosts` 和 SSH 密钥。

> **这是自用项目，不是正式对外产品**：功能、接口、行为都可能随时调整，不保证向后兼容，也不提供支持承诺。

## 现状

- 版本：**v0.5.3**
- 平台：仅 Windows 10/11（Tauri 2）；macOS / Linux 未验证
- 产物：GitHub Actions 构建的 NSIS 安装包（`SSH-AT_x64-setup.exe`），挂在 Release 上

## 功能

- **主机**：可视化增删改查 `~/.ssh/config`；信任状态（known_hosts）可点击直达对应记录
- **已知主机**：独立页面管理 `known_hosts`，清理孤儿记录、批量删除、添加为主机
- **密钥**：生成（Ed25519 / RSA / ECDSA）、查看指纹、复制公钥、删除；显示「被哪些主机使用」
- **配置编辑器**：Monaco 编辑原文，保存前自动备份，带冲突检测与二次校验
- **备份**：时间戳备份，可浏览 / 恢复 / 删除
- **总览**：主机 / 密钥 / 已知主机 / 备份数量 + 简单健康检查
- **其他**：中英双语、明暗主题、系统托盘（关闭最小化到托盘）、自绘标题栏

## 构建（Windows）

需要 Node 20+、Rust 工具链、WebView2。

```bash
npm install
npm run tauri dev      # 开发（需要本机有 Rust）
npm run tauri build    # 打包
```

发版方式：改好版本号后打 tag，触发 `.github/workflows/build-release-x86_64.yml` 自动构建并发布安装包。

> 本机（笔记本）没有 Rust 工具链，平时改完只做前端 `tsc` / `vite build` 校验，后端靠 CI 编译。

## 说明

- 每次保存都会先备份到 `~/.ssh-at/backups/`，可在「备份」页恢复。
- 主题偏好存在 localStorage；窗口在主题应用完成后才显示，避免启动时标题栏闪。
- 自用为主，遇到问题自己改；不接受 PR 承诺。

## License

Apache 2.0
