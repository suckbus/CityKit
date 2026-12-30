# CityKit

CityKit 是一款基于 **Rust + egui** 编写的 Windows 原生多启动器工具箱，用于集中管理本机安装的 VODKA、Tequila、Vodka Continued、LarpMoreBetter、LarpCity、Victory Bogdy、Larp、Suspect 等启动器，提供运行库镜像加速安装、更新与汉化提示、官方便携与共存隔离，以及 Menyoo DX12、Kerosene 修改器的扫描导入、镜像下载、真实安装与卸载。

单文件可执行程序（`CityKit.exe`），无需额外安装运行环境。

> 作者 B 站：[DDBirds](https://space.bilibili.com/192426856)

## 界面预览

| 总览与实例管理（都市主题） | 运行库镜像加速与独立清单 |
|---|---|
| ![总览与实例管理](assets/preview/overview-city.png) | ![运行库镜像加速](assets/preview/runtimes-city.png) |
| **修改器中心（Menyoo DX12 / Kerosene）** | **版本功能说明面板（Patch Notes）** |
| ![修改器中心](assets/preview/mods-city.png) | ![版本功能说明面板](assets/preview/patch-notes-city.png) |
| **深色主题总览** | **浅色晴空主题总览** |
| ![深色主题总览](assets/preview/overview-dark.png) | ![浅色晴空主题总览](assets/preview/overview-light.png) |

## 功能特性

### 1. 多启动器识别与实例总览
- 识别系统应用数据目录与用户添加的扫描根目录中的启动器目录与程序版本（读取可执行文件版本信息），优先使用启动器官方图标，未识别项使用字母标识兜底。
- 支持列表与卡片视图切换、左侧工作台上方实例下拉选择、手动修改识别目录、一键打开启动器目录。
- 默认已识别启动器排在前面，支持手动排序开关；侧栏实时显示镜像加速线路延迟测速结果。

### 2. 运行库镜像加速与独立清单
内置三套独立的运行库哈希清单，不同启动器的运行库与 MFG 等核心组件互不混用：
- **VODKA**：10 个包（基准 VODKA 0.9.2，MFG 1.7.3）。
- **Vodka Continued**：12 个包（基准上游 `vodka-continued-1.1.4`，专属 MFG 1.8.1），区分推荐包与可选包，避免不同版本 MFG 互相覆盖；两个神经渲染可选包共用的大型压缩包支持本地缓存复用。
- **Tequila**：15 个包（基准 Tequila `v1.0.0`，MFG 1.8.2），支持可选组件单独选择安装。

运行库安装能力：
- **与官方一致的落盘目录**：按生效配置中核心程序 `larpExe` 所在目录解析运行库根目录，与启动器官方行为保持一致；检测到多个启动器共用目录可能互相覆盖时给出醒目提示。
- **镜像加速与安全安装**：GitHub 源按「主镜像 → 备用镜像 → 直连」顺序尝试；NuGet 与非 GitHub 源直连。支持 `.zip` 与 `.7z` 安全解压；带整包 pin 的归档先验整包 SHA-256，所有成员文件逐个校验 SHA-256，通过临时文件原子替换目标。支持本机同哈希文件复用、带 pin 大包本地缓存复用、后台下载取消与临时文件清理。
- **灵活安装与修复**：支持一键安装推荐组件、单独安装指定可选包，以及只针对异常与损坏包的修复；运行库页可对照上游最新版本标签检查清单基准。

### 3. 更新与汉化提示（只提示，不自动替换）
- 支持多源更新查询：GitHub 按「直连 API → 镜像加速 API → `releases.atom`」回退；自建 Gitea 源（如 Vodka Continued、LarpCity）直接查询官方 Releases 接口。
- 汉化提示匹配作者维护的公开汉化仓库（`suckbus/vodka-zh`、`suckbus/vodka-continued-zh`、`suckbus/LarpMoreBetter-zh-CN`、`suckbus/larpcity-launcher-zh`、`suckbus/Victory-Bogdy-zh-CN`）；Tequila 识别官方内置简体中文。
- 更新检查入口只提供打开官方发布页或复制镜像加速链接，不会自动下载替换启动器、汉化或修改器；修改器的真实安装 / 重装在你二次确认后才会按所选来源下载或读取官方包。

### 4. 官方便携与共存隔离
- 为具备官方根目录便携机制的启动器提供开关：**VODKA**、**Vodka Continued**、**Tequila**。
- **Vodka Continued 共存隔离**：底层开启 VC 官方便携模式（`vodka-portable.txt` / 本地 `launcher-config.json`），并额外将核心 `larpExe` 指向 VC 本目录程序、独立数据与缓存目录（可选复制一份原数据目录副本），避免与原版 VODKA 继续共用配置与运行库。
- **Tequila 便携**：按官方触发规则开启便携并重定向数据目录。
- **备份与还原**：便携隔离改动前自动备份到备份目录下的 `Isolation` 子目录（默认位于 `CityKitData\backups\Isolation`），关闭便携（含还原隔离）将触发文件移入时间戳备份目录而非直接删除，支持中途失败自动回滚；跨启动器共享目录或目录联接有冲突提醒。

### 5. 修改器中心（Menyoo DX12 与 Kerosene）
修改器页两张安装卡默认跟随左侧当前启动器实例并识别其中的修改器安装状态，也可在下方手动导入任意目录路径（导入后进入安装 / 卸载弹窗的快速选择候选，导入条下方同时显示该目录的识别结果）；两种修改器均支持**本地导入 zip 或已解压的官方包目录**安装，或按上游最新版本经镜像加速在线下载安装。修改器压缩包不随 CityKit 分发，下载缓存保存在 `CityKitData\mod-cache\`。更新检查只做提示并打开官方 Release 页面（Kerosene 上游按 Releases 列表最高版本含 alpha 预发布通道查询，Menyoo DX12 查询最新稳定版）。

**Menyoo DX12**：
- **安装**：按上游 Release 完整包（非纯联机精简包）下载或读取本地包，核对官方 `SHA256SUMS.txt`（清单优先直连 GitHub，镜像作回退，解压缓存同时校验关键脚本与二进制哈希），支持极速完整包（Chaos Pack）开关。底层调用官方包内 `scripts/install.ps1`（隐藏窗口运行、不传 `-SkipBuild`（官方脚本优先使用包内预编译二进制，缺失预编译时才保留自行构建回退）、不传防火墙提权参数），支持注入代理选择（`dxgi` 官方默认 / `version` / `mods`）与安装模式（`trainer` / `online` / `both`），注入代理默认 `dxgi`（已安装目标自动沿用其现有模式、注入位置与 Chaos 选项），菜单键默认保持原键位不改动、可在安装向导中预置 F4/F5/F6/F7/F8/F10/Insert。可勾选预置简体中文（在 `menyooConfig.ini` 写入 `language = zh-CN`）与菜单键，原配置自动在数据目录生成 `.installer-backup-*` 备份；选择 `mods` 注入且检测到目标目录已装 Kerosene 时给出共存与菜单键避让提示。
- **卸载**：调用官方 `install.ps1 -Uninstall`（仅对仍检测到官方安装标记的目录执行，内核层二次校验安装标记，未安装目录一律跳过），运行前 CityKit 额外把用户配置与脚本移入备份目录并二次确认。卸载后会复核官方安装标记与代理 DLL 均已清除，保留 runner 自身文件与空 `mods` 目录；结果说明官方 `Menyoo-Backup-*` 备份位于目标目录旁，并给出 CityKit 预备份目录完整路径。防火墙规则未提权不自动删除（如需清理手动删除 `Menyoo DX12 Co-Op UDP`）；其它目录发现的 Menyoo 残留副本仅在日志中提示，不自动删除。

**Kerosene**：
- **中文安装流程**：中文安装向导指定目标目录，自动识别包系（Larp 系 `larp` 包或 Victory·Darner 系 `victory-darner` 包）并显示官方默认热键参考，驱动官方包内 `install.bat /y /nopause "<目标>"`（隐藏窗口运行）完成包系识别、布局部署、重复副本迁移、加载器放置与 SDL3 处理。安装后按官方 `update.bat` 规则用 `/which` 定位实际落盘目录并逐字节比对 `Kerosene.asi` 的 SHA-256；随后自动写入 `mods\Kerosene\settings.ini` 的 `language=zh-CN` 启用中文界面（原 ini 自动备份为 `settings.ini.ck-bak-*`），热键冲突给出提示（默认 F4/F5/F6/F7 随包系不同，界面有参考提示）。
- **安全卸载**：官方无卸载批处理参数，按官方 `INSTALL.txt` 卸载清单把 Kerosene 核心文件与确认归属的 `xinput1_4.dll` 加载器（与包内加载器哈希一致或含 `ViceHook` 特征）**移入备份目录**而非硬删；加载器归属无法确认时单独列出由你勾选确认；绝不永久删除被移走文件、绝不触碰其它 `.asi` MOD，目标 `mods` 或其上级目录为符号链接/联接时直接拒绝执行以防穿透（Kerosene 子目录内的个人设置/截图/音乐随目录完整移入备份，可随时取回）；`SDL3.dll` 默认保留并说明原因。

### 6. 启动器卸载清理（预演导出）
- 启动器卸载页按程序文件、缓存、用户数据等分类统计占用大小；目录联接（Junction）单独标识且不穿透统计链接目标；MOD、存档与配置备份等受保护项目默认不勾选。
- 当前启动器卸载清理界面保持预演模式，导出 JSON / TXT 清理清单报告到 `CityKitData\dry-run`，不直接删除文件；菜单键冲突参考规划可通过 Kerosene 卡片的「布局规划」按钮导出 Kerosene 文件操作规划。

### 7. 外观、日志与辅助工具
- 内置三套主题配色：**都市**（默认）、**深色**、**浅色**，支持顶栏切换、快捷键 `Ctrl + T` 与平滑过渡动画。
- **更新内容查看**：点击左上角 CityKit 图标或版本号即可打开当前版本 Patch Notes；顶部「检查更新」用于查询各启动器官方源与汉化仓库的新版本，设置页「立即检查 CityKit 更新」用于查询本软件新版本并显示结果（可点「Release 页」按钮打开页面查看），均只提示不自动替换程序。
- **运行日志与错误报告**：运行日志页集中查看扫描、校验、镜像回退记录；右下角「查看日志」旁的警示三角图标可一键复制诊断报告到剪贴板（包含版本、实例与运行库路径状态、最近任务与警告/错误日志，自动脱敏本机用户名目录），只复制不上传。

## 运行环境与数据目录
- **系统要求**：Windows 10 / 11 64 位，支持 OpenGL 的系统显卡驱动；Menyoo DX12 官方安装脚本运行时调用系统自带 `powershell.exe`，Kerosene 调用系统自带 `cmd.exe`（均为隐藏窗口）。
- **字体说明**：中文字体在运行时从 Windows 系统字体目录读取，不随软件分发中文字体文件；程序内嵌的 egui 默认西文字体按其原许可保留声明（见随附的 `THIRD-PARTY-NOTICES.md`）。
- **建议运行位置**：建议放在独立的工具目录（例如 `D:\GameTools\CityKit`）下运行；直接从桌面运行时软件会给出放置位置建议，也可选择继续。
- **数据目录**：默认在 `CityKit.exe` 同级目录创建 `CityKitData\` 保存配置、隔离备份、修改器下载缓存与卸载备份（`mod-cache\`、`backups\` 等子目录）；同级目录无写入权限时自动改用 `%LOCALAPPDATA%\CityKit`。
- **扫描范围**：默认不全盘扫描；自动检查常见的系统应用数据目录，其他安装位置可在设置页添加扫描根目录或手动指定。

## 下载与自行构建

### 直接下载
在 GitHub Releases 下载对应版本的 `CityKit-vX.Y.Z-windows-x64.zip`，解压后运行其中的 `CityKit.exe`。压缩包内随附 `CityKit.exe`、`README.md`、完整许可文本 `LICENSE`、`THIRD-PARTY-NOTICES.md` 与 `SHA256SUMS.txt`；对应版本的完整源代码可通过该 Release 相同版本 tag 的 Source code 压缩包获取（GPLv3 对应源码要求）。

### 从源码构建
环境：Rust stable（edition 2021）与 Windows MSVC 工具链。

```powershell
cargo test --workspace
cargo build --release -p citykit
# 产物：target/release/CityKit.exe
```

## 安全说明
- **确认、备份与核验分离**：识别、扫描与统计默认只读；运行库安装、便携隔离、修改器真实安装与卸载均需用户确认后执行。便携隔离与修改器卸载先备份受影响配置；运行库与修改器在线包均核对 SHA-256 后写入，压缩包解压过滤路径穿越与符号链接项。
- **不结束进程、不提权**：安装与卸载前若检测到目标启动器或相关运行进程，提示手动退出并阻断；不申请管理员权限（不弹 UAC），不强杀任何进程；子进程管道超时和取消只清理本工具派生且仍在运行命令的子进程树。
- **网络与隐私**：仅访问内置运行库官方源（及配置的镜像加速站）、Menyoo DX12 / Kerosene 官方 Release 与校验清单地址、GitHub / Gitea 发布信息接口与用户自更新仓库，无遥测、无后台上传。本地导入的修改器包默认在线比对官方清单，联网失败时明确提示「本地导入包未做在线哈希校验」并在界面展示。

## 开源许可证与第三方说明
- 本项目自有代码采用 **GPL-3.0-only**（仅限 GPL 3.0）许可证开源，完整许可文本见 [LICENSE](LICENSE)；第三方字体与依赖许可声明见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。
- **第三方图标**：`assets/` 下各启动器相关图标与名称版权归各自项目作者所有，仅用于识别对应程序，不包含在本项目 GPL-3.0 许可证授权范围内。界面中文字体由用户本机系统提供。
- **运行库清单来源**：运行库下载地址与哈希整理自各启动器官方构建脚本与对应版本源码中的运行库配置；运行库本体（MFG-Unlocker、OptiScaler、DLSS 等组件）版权归各自作者所有，本仓库不分发第三方运行库文件本体。
- **主要开源依赖**：`egui` / `eframe`、`ureq` / `rustls`、`sevenz-rust`、`zip`、`image`、`serde`、`sha2`、`windows-rs` 等，感谢各开源项目维护者。
