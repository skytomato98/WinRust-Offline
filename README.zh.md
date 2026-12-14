<p align="center"><img src="assets/logo.svg" alt="WinRust Offline" width="160"></p>

# WinRust Offline

**本项目 fork 自 [Lemxy/WinRust](https://github.com/Lemxy/WinRust)，是独立维护的本地运行版本。** 原项目及其贡献者实现了 Windows 外壳、任务栏、资源管理器、搜索、任务管理器和配套工具。本 fork 在原有代码上增加离线限制和任务栏改进，不是上游官方发行版。

[English](README.md) · [原项目](https://github.com/Lemxy/WinRust) · [本地运行说明](OFFLINE.zh.md)

保留上游 Git 历史和原有 [MIT](LICENSE-MIT) / [Apache-2.0](LICENSE-APACHE) 许可证。修改基于上游 `c46def6e53f3`，版本 0.8.1。

## 本 fork 的修改

- 同一应用的多个窗口合并显示；主屏、副屏均支持鼠标悬停显示实时缩略图，点击预览即可切换窗口。“每个窗口单独显示”仍可选。
- 副屏开始按钮支持右键 Win+X 菜单，菜单显示在对应屏幕。
- 隐藏图标面板中右键应用图标时，面板保持展开，应用右键菜单可以正常交互；点击外部区域再收起。
- 托盘位置查询始终返回实际绘制的图标矩形；移出后不再跟随鼠标漂移，并保留上次悬停所在显示器。Version 4 浮窗事件以图标中心为锚点。
- 副屏 QQ NT 浮窗增加首次显示保护：在悬停通知发出前暂时遮住待复用的隐藏窗口，由独立事件线程跟踪窗口变化；目标位置连续稳定至少 120 毫秒后再恢复显示，减少“主屏先闪一下再移到副屏”的竞态。普通窗口恢复原区域，不调整其位置。
- 对 QQ NT 浮窗错误限制在主屏的行为增加兼容处理，浮窗跟随悬停图标所在显示器；鼠标从图标移入浮窗时保持展开，离开两者后收起。只调整本次悬停新出现的 QQ 浮窗。
- 转发托盘移入、悬停、移出通知，支持 QQ/TIM 等应用显示它们自己的未读消息浮窗。WinRust 不读取聊天内容，实际行为取决于应用自身的托盘实现。
- 音量条右侧增加播放设备选择器；切换默认设备后，音量控制跟随当前设备。
- 修复任务栏设置选项无法点击切换，以及文件管理器滚动条配色问题。
- 任务管理器在选中进程后支持 `Alt+E` 结束任务；列表获得焦点时也支持 `Delete`。搜索框中 `Delete` 仍用于删除文字，按 `↓` 可转到结果列表。长按结束任务快捷键只触发一次。
- 去掉任务栏右下角的重启、关机按钮。

## 本地运行范围

安装器不检查或下载更新，不进行后台远程替换；每次安装、卸载都会清理旧的 `WinRust-update` 任务。组件只来自安装包内嵌文件，旁置 `payload` 目录不能覆盖内嵌组件。

禁用在线模组商店、模组下载、外部命令/脚本模组、模组登录启动和网络接口。禁止添加 Defender 排除项及关闭 VBS/内存完整性，旧操作的撤销路径仍保留。

安装时为已安装的 WinRust 程序添加 Windows 防火墙出站阻止规则。保留本地索引、音频、窗口管理及 Windows 网络设置等功能。规则依赖本机防火墙启用，也不约束用户自行启动的第三方程序。

实验性 `plugins/chrome-rs` 已移除 HTTP 传输，仅保留本地页面功能。它不包含在安装包中；由于本机缺少其锁定版本的依赖，该组件尚未完成构建验证。

纯本地运行不能保证绝对没有恶意代码或漏洞，也无法排除操作系统、依赖或构建工具被篡改的风险。对来源有要求时，应审阅源码并自行构建。

## 构建

环境：Windows x64、Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。首次准备锁定的依赖缓存：

```powershell
cargo fetch --locked
cargo fetch --locked --manifest-path plugins/rust-search/Cargo.toml
```

随后构建安装包：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-all.ps1
```

脚本使用 `--locked --offline`。输出为 `target\release\plugin-launcher.exe`，组件已嵌入其中。准备依赖缓存和 GitHub Actions 构建环境可能联网；安装版没有远程更新功能。

本 fork 已移除单元测试、集成测试、测试数据、自测命令、回归/基准测试工具及测试专用依赖。CI 只构建安装包，不运行测试套件。

## 安装、更新与卸载

以管理员身份运行本地构建的安装包，选择所需组件。程序会修改 Windows 外壳集成，可替换任务栏或资源管理器外壳。更新时再次运行本地安装包，原有设置会保留。

```powershell
plugin-launcher install topbar --yes --lang zh
plugin-launcher update topbar --lang zh
plugin-launcher list
```

安装后在 Windows“已安装的应用”中显示为 **WinRust Offline**。可以从该入口、安装包的移除功能，或命令行卸载：

```powershell
plugin-launcher rollback --yes
```

可选的 `purge` 会永久移除部分 Windows 捆绑应用，不在默认安装范围内，无法撤销应用删除。

## 原项目与许可

原项目：**[Lemxy/WinRust](https://github.com/Lemxy/WinRust)**。

本 fork：**[skytomato98/WinRust-Offline](https://github.com/skytomato98/WinRust-Offline)**。

其它语言的上游文档保留作参考，其中可能包含本 fork 已禁用的功能；本 fork 的行为以本页、英文首页和本地运行说明为准。再分发时请保留原作者版权及许可证声明。
