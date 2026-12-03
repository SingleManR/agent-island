# Agent Island · Windows 开发者灵动岛

专为多开 **VS Code + Kilo Code** 并行开发打造的 Windows 顶部悬浮灵动岛（基于 **Tauri v2 + Rust Win32 + React + `@kilocode/plugin`**）。

## ✨ 核心特性

- **一窗一图标（自动上下岛）**：每个打开的 VS Code（Kilo Code）窗口自动连接本地 `ws://127.0.0.1:17380` 并在顶部胶囊生成专属图标，关闭窗口自动移除。
- **最大化贴顶 + 透明区 100% 鼠标穿透**：
  - 默认贴合在屏幕正顶端（`y = 0`），高度仅 `34px`，刚好嵌入最大化 VS Code 标题栏中间空白处。
  - Rust 层以 28ms 帧率对可见胶囊区域做 Win32 `WS_EX_TRANSPARENT` 动态命中检测——**胶囊外的透明动画画布 100% 鼠标穿透**，绝不遮挡浏览器标签页或编辑器菜单。
  - 按住左侧拖拽手柄可沿屏幕顶端水平移动位置，双击手柄一键回到正中央。
- **四色状态光环**：
  - 🟠 **橙色呼吸 + 角标**：等待你审批权限（命令执行 / 外部目录）或回答提问
  - 🟢 **绿色脉冲**：正在写代码 / 调用工具执行中
  - 🔵 **蓝色高亮**：本轮对话刚完成（未读提醒）
  - 🔴 **红色高亮**：执行出错
- **悬停预览 & 免切窗后台操控**：
  - 鼠标悬停在任意窗口图标上丝滑展开详情卡片，实时查看**正在修改的文件、当前工具动作、最近对话内容**。
  - 遇到权限确认时，直接在岛上点击 **「允许一次」「始终允许」「拒绝」**，或底部输入一句话回车发送——**Kilo Code 在后台实时继续跑，键盘焦点自动归还给你当前正在工作的窗口**！
- **毫秒级窗口唤醒 & 全局热键**：
  - **点击图标** 或按 **`Alt + 1 ~ 9`**：通过 Win32 `HWND` 匹配（同名多工作区自动回退 `code --reuse-window`）瞬间将对应 VS Code 窗口置顶唤醒。
  - **`Alt + I`**（或左键点击右下角系统托盘图标）：固定展开 / 收起灵动岛面板。

## 🚀 快速使用

1. **直接启动灵动岛**：
   双击运行 [`start-island.cmd`](./start-island.cmd)，或在终端执行：
   ```powershell
   npm.cmd run tauri dev
   ```
2. **Kilo Code 自动连接**：
   把插件挂到 Kilo Code 的全局插件目录 `%USERPROFILE%\.config\kilo\plugins\agent-island.js`，建议用软链接指向本仓库的 [`kilo-plugin/agent-island.js`](./kilo-plugin/agent-island.js)：
   ```powershell
   New-Item -ItemType SymbolicLink `
     -Path "$env:USERPROFILE\.config\kilo\plugins\agent-island.js" `
     -Target "$PWD\kilo-plugin\agent-island.js"
   ```
   - 新打开的 VS Code 窗口在激活 Kilo Code 时会**自动上岛**。
   - 若启动灵动岛前已有打开的 VS Code 窗口，也会在 2.5 秒内自动重连上岛（如果是刚安装插件前就已打开的旧窗口，在 VS Code 中执行一次 `Developer: Reload Window` 即可加载新插件）。

## 📁 目录结构

```
agent-island/
├─ src/                    React 前端
│  ├─ App.tsx              灵动岛主视图与状态机
│  ├─ components/          胶囊图标、悬停详情卡
│  └─ styles.css           四色光环 / 动画
├─ src-tauri/              Rust 桌面端
│  └─ src/
│     ├─ lib.rs            Tauri 入口、命令注册、窗口装配
│     ├─ state.rs          多窗口会话状态聚合
│     ├─ win32.rs          窗口查找、命中检测、焦点归还、置顶唤醒
│     └─ ws_server.rs      本地 ws://127.0.0.1:17380 服务
├─ kilo-plugin/            Kilo Code 全局插件（上报状态 / 接收岛内指令）
├─ build-island.ps1        一键构建：前端 + Rust release → app\
└─ start-island.cmd        启动已构建的 app\AgentIsland.exe
```

## 🛠 构建

```powershell
npm install
npm run build            # 仅前端
.\build-island.ps1      # 前端 + Rust release，产物输出到 app\AgentIsland.exe
```

> `build-island.ps1` 中的 Node.js / Rust / MinGW 路径按本机环境写死，换机器需改成实际路径或直接 `npm.cmd run tauri build`。

## 📦 环境要求

- Windows 10 / 11 (x64) + WebView2 Runtime
- Node.js 18+、Rust stable
- VS Code + [Kilo Code](https://kilocode.ai) 扩展

