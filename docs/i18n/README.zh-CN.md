<h3 align="center"><a href="../../README.md">English</a> &nbsp;|&nbsp; 简体中文 &nbsp;|&nbsp; <a href="README.ru.md">Русский</a> &nbsp;|&nbsp; <a href="README.tr.md">Türkçe</a> &nbsp;|&nbsp; <a href="README.es.md">Español</a></h3>

> 本文是 [English README](../../README.md) 截至提交 `976fedb`（版本 0.1.4-beta，2026-12-30）的译文。如果英文 README 在那之后有所改动，请以英文版为准。

<p align="center">
  <img src="../media/hero-remote.gif" alt="Ony 用 Tab Tab 从显示 Windows 桌面的 RDP 标签页切换到显示 macOS 桌面的 VNC 标签页，再切换到一个 SQL 标签页，在其中输入并运行查询，然后切换回来" width="100%">
</p>

<p align="center">
  <img src="../media/rdp-windows.png" alt="显示 Windows 11 桌面的 RDP 标签页（示意图）" width="32%">
  <img src="../media/vnc-ubuntu.png" alt="显示 Ubuntu 24.04 桌面的 VNC 标签页（示意图）" width="32%">
  <img src="../media/vnc-macos.png" alt="显示 macOS 桌面的 VNC 标签页（示意图）" width="32%">
</p>

<p align="center"><sub>通过 RDP 连接 Windows，通过 VNC 连接 Ubuntu 和 macOS。远程画面是
Windows 11、Ubuntu 24.04 和 macOS 的截图，放在 Ony 的标签页中（版权信息见
<a href="../../NOTICE">NOTICE</a>）。</sub></p>

<p align="center">
  <img src="../media/hero-ssh.png" alt="Ony 的标签页中开着多个 SSH 会话，服务器上正在运行 htop" width="49%">
  <img src="../media/hero-sql.png" alt="Ony 数据库标签页中的一条 SQL 查询及其结果" width="49%">
</p>

# Ony

**Ony 是一款以安全为先的远程连接管理器。** 它把 SSH、SFTP、RDP 和 VNC 会话、SMB 文件共享、
SQL 数据库以及 Web 控制台集中在一个窗口里。所有密码都保存在用 Argon2id 派生密钥加密的文件中，而且每次保存都会签名，因此文件一旦被人背着你改动，就会被发现。

Ony 是用 Rust 对 [mRemoteNXT](https://github.com/cremenescu/mRemoteNXT) 的彻底重写，以安全为核心，同时兼顾可移植性、速度和较低的内存占用。它通过 [GPUI](https://www.gpui.rs)（Zed 编辑器所用的框架）用 GPU 绘制界面，终端运行在 Alacritty 的引擎上，并使用系统自带的 Web 视图。没有 Electron，也不捆绑浏览器。在 mRemoteNXT 的功能之外，Ony 还能直接连接 **SQL 数据库**（SQL Server、PostgreSQL、MySQL、
MariaDB、Oracle 和 SQLite），在标签页中打开 **HTTP 和 HTTPS 界面**，并提供一个 Norton Commander
风格的**双栏文件管理器**，可通过 SFTP 和 **SMB** 在任意方向复制文件：在服务器之间、Windows 共享和 NAS
设备之间，以及与本机之间。它可以从**密码管理器**（KeePass、1Password、Bitwarden、Passbolt 和
Proton Pass）读取密码，**扫描网络**以发现可添加的服务器，并通过 **Git 同步**让团队的连接文件保持一致。

> **与 mRemoteNXT 不向后兼容。** Ony 把连接保存在自己的 `.ony` 格式中，mRemoteNG 和 mRemoteNXT
> 无法打开这种格式，而且 Ony 从不写入 `confCons.xml`。
> 它可以**导入**现有的 mRemoteNG 和 mRemoteNXT 文件：打开一个 `confCons.xml`，Ony 会在其旁边
> 把它转换成一个 `.ony` 文件，原文件保持不变。

**[下载 Ony](https://github.com/Sceptive/Ony/releases/latest)**：所有安装包都在发布页面的
**Assets** 下，每个系统都附有一个包含校验和的 `.sha256` 文件。

| 系统 | 文件 | 说明 |
|---|---|---|
| macOS | `Ony-<version>-macos-arm64.dmg` | Apple silicon，macOS 26 或更新版本。使用 Sceptive 的 Developer ID 签名，经过 Apple 公证，可自动更新。 |
| Windows | `Ony-<version>-windows-x64.msi` | x64。可自动更新。尚未进行代码签名，因此 Windows 会在运行安装程序前询问。 |
| Linux | `.AppImage`、`.flatpak`、`.deb`、`.rpm` 或 `.pkg.tar.zst` | x86_64，未签名。更新来自包管理器、AppImageUpdate 或 Flatpak。各个包在哪些发行版上测试过，见 [docs/LINUX_SUPPORT.md](../LINUX_SUPPORT.md)。 |

Ony 跟随系统外观，使用 Tokyo Night 的深色或浅色主题：

<p align="center">
  <img src="../media/light-sql.png" alt="浅色主题下的 SQL 标签页" width="49%">
  <img src="../media/light-encryption.png" alt="浅色主题下的 Change encryption（更改加密）对话框" width="49%">
</p>

## 目录

- [窗口](#窗口)
- [安全](#安全)
- [密码管理器](#密码管理器)
- [Tab Tab：连接切换器](#tab-tab连接切换器)
- [SQL 数据库](#sql-数据库)
- [网络扫描](#网络扫描)
- [SSH、SFTP 与终端](#sshsftp-与终端)
- [文件管理器：双栏中的 SFTP 与 SMB](#文件管理器双栏中的-sftp-与-smb)
- [SMB 文件共享](#smb-文件共享)
- [远程桌面：RDP 与 VNC](#远程桌面rdp-与-vnc)
- [Web 界面：HTTP 与 HTTPS](#web-界面http-与-https)
- [Quick Connect](#quick-connect)
- [组织连接](#组织连接)
- [团队工作区](#团队工作区)
- [速度与内存](#速度与内存)
- [平台](#平台)
- [Ony 与同类工具对比](#ony-与同类工具对比)
- [从 mRemoteNG 或 mRemoteNXT 迁移](#从-mremoteng-或-mremotenxt-迁移)
- [连接文件](#连接文件)
- [构建与测试](#构建与测试)
- [许可证](#许可证)
- [关于 Sceptive](#关于-sceptive)

## 窗口

每个连接文件对应一个窗口：左侧是连接树，右侧是它们的标签页，顶部横贯一条工具栏。

- **New connection**（新建连接），旁边的箭头可用于新建文件夹或指定协议的连接。
- **连接树的按钮：** 新建文件夹、保存、全部展开与折叠、排序，以及编辑所选连接。
- **Sync**（同步），位于 Save 之后，在文件位于带有远程仓库的 Git 工作副本中时出现，旁边的箭头用于设置同步频率（见 [Git 同步](#git-同步)）。
- **文件夹在打开文件时默认折叠。** *Settings › Appearance › Open folders as the file marks
  them* 会改为展开那些 mRemoteNG 保存为展开状态的文件夹。
- **Quick Connect**（快速连接），一个单独的输入框：可以输入要连接的地址，或要扫描的网络。按 Return
  后会在对话框中询问其余信息（见 [Quick Connect](#quick-connect)）；箭头会列出以前用过的地址，鼠标悬停在输入框上会概述它能接受的内容。
- **右侧：** 文件的名称和所在文件夹、本地 shell、Settings 和菜单。

状态栏显示当前标签页的连接、协议和地址，并在文件有未保存的更改或为只读时给出提示。

## 安全

Ony 如实看待连接文件的本质：一份你能访问的所有机器及其密码的清单。下文大部分内容都在
**Settings › Security** 中设置；文件如何加密和签名见 [docs/ONY_FORMAT.md](../ONY_FORMAT.md)，尚待完成的工作见 [docs/ONY_SEC_PLAN.md](../ONY_SEC_PLAN.md)。

<p align="center">
  <img src="../media/encryption.png" alt="Change encryption：AES-256-GCM 或 ChaCha20-Poly1305，Argon2id 或 PBKDF2-SHA1，只加密密码或加密整个文件" width="49%">
  <img src="../media/tampered.png" alt="在 Ony 之外被改动过的文件以只读方式打开" width="49%">
</p>

- **每个文件都有主密码。** 新文件会获得一个随机生成的 24 位主密码，只显示一次。mRemoteNG 众所周知的内置密码（`mR3m`）会被拒绝，以它导入的文件会以只读方式打开，直到你为它设置一个专属密码。
- **Argon2id 密钥派生。** 主密码通过使用 64 MiB 内存的 Argon2id 转换为文件密钥，因此对被盗文件的每次猜测都要同时付出内存和时间的代价，在显卡上尤其如此。对于需要它的文件，仍可使用 PBKDF2-SHA1。
- **AES-256-GCM 或 ChaCha20-Poly1305。** 每个存储的密码都用认证加密算法封装。
  *File › Change encryption…* 可以在不同的加密算法和密钥派生方式之间切换文件，并重新封装每个值；它还能加密整个文件：不只是密码，名称、主机、用户名和文件夹也一并加密。
- **篡改检测。** 每次保存都会用文件密钥计算 HMAC-SHA256 签名。如果没有主密码的人编辑了文件，比如把某个连接指向另一台机器，Ony 会以只读方式打开它，明确告知，并等待你检查后接受。删除签名同样会被发现。但换回一份旧的、当时已正确签名的文件副本则无法发现：签名无法把它与真实文件区分开。
- **锁定。** 打开的文件会在一段时间无输入后锁定（1、5、15、30 或 60 分钟，或从不；默认 15 分钟），也会在屏幕锁定或 Mac 睡眠时锁定，或通过 *File › Lock*（⌃⌘L）立即锁定。锁定会清除主密码和密钥。已打开的会话在锁定画面背后继续运行，直到你解锁；重新连接某个会话前会先要求输入主密码。
- **Touch ID。** 当主密码保存在钥匙串中时，Ony 只有在通过 Touch ID、Apple Watch 或 Mac 的登录密码验证后才读取它。这是 Ony 自己的检查：其他程序仍可向钥匙串请求该项目，届时钥匙串会询问你。
- **剪贴板上的密码。** 复制的密码会被标记为隐藏内容，因此剪贴板管理器会跳过它，它也只留在这台 Mac 上；并且会在 30 秒后清除（可设为 10 到 120 秒，或从不），除非你在此期间又复制了别的内容。密码和密钥使用后会从内存中抹除。
- **SSH 主机密钥。** 第一次连接某台机器时，Ony 会显示其密钥的指纹，并在信任前询问你。密钥变化时会被拒绝并给出解释，Ony 会提供忘记旧密钥并重新连接的选项。
- **数据库证书。** 当 PostgreSQL 连接设置为信任服务器证书时，Ony 会记住它见到的第一张证书，并拒绝其他任何证书。SQL Server 和 MySQL/MariaDB 的驱动不会把证书交给 Ony，因此在这些数据库上“信任”意味着接受任何证书。Oracle 的驱动始终会检查证书及其主机名，因此 Oracle 没有“信任”设置。
- **屏蔽屏幕捕获。** 当屏幕上可能出现密码时（新的主密码、连接编辑器、来自 ssh 的提问），Ony 的窗口在
  macOS 和 Windows 上都会被排除在截图和屏幕共享之外；你也可以改为始终屏蔽或从不屏蔽。在 macOS 15 及更新版本上，基于 ScreenCaptureKit 的屏幕共享工具仍可捕获这些窗口。
- **系统的密钥存储。** 主密码和密钥口令可以保存在钥匙串、Windows 凭据管理器或 Secret Service 中。在 macOS 上，此功能默认关闭，需要你手动开启。

**防范恶意服务器和他人提供的文件。** 你所连接的机器，或别人交给你的连接文件，最多只应能拿到原本为它准备的那一个密码：

- **SSH 只回答 ssh 自己的提问。** 服务器可以在登录过程中用任意措辞提出自己的问题，包括
  “Enter passphrase for key '~/.ssh/id_ed25519'”或冒充另一台机器的密码提示。ssh 会给这些问题标注提问的机器，而 Ony 只会用文件中该机器自己的密码回答它的问题，别无其他：绝不提供密钥口令，也绝不提供跳板机或其后方机器的密码。对于不做这种标注的、早于 OpenSSH 8.4 的 ssh，Ony 不会交出存储的口令，并且只在没有跳板机时才用存储的密码作答。
- **外部工具从不执行连接中的值。** 工具的 `%Host%`、`%Name%` 及其他宏以环境变量（`ONY_HOST`、
  `ONY_NAME`……）的形式传入其命令行，并按其周围的引号方式写入。即使主机名或名称被构造成可以跳出引号，例如 `echo '%Name%'` 中的 `'; rm -rf ~ #`，它也只会作为文本传入，绝不会被执行，无论模板是否给宏加了引号。
- **VNC 不会把账户交给未经验证的加密。** VeNCrypt 的 TLSPlain 在无法证明对端身份的 TLS 中发送用户名和密码，因此中间的任何人都可能截获它们。除非连接经由 SSH 跳板机，否则 Ony 会拒绝 TLSPlain 并说明原因。带有证书（X509）的服务器会按其自身名称进行校验，经由隧道时也是如此。
- **密码可以留在密码管理器中。** 连接可以从 KeePass、1Password、Bitwarden、Passbolt 或 Proton Pass
  而不是文件中读取密码及用户名，并在连接建立后立即释放它们（见 [密码管理器](#密码管理器)）。
- **复制的密码只留在这台 Mac 上。** 剪贴板上被标记为密码的内容，无论来自 Ony 还是 1Password 之类的密码管理器，都不会提供给 RDP 和 VNC 会话。窗口锁定期间，其 RDP 会话完全得不到剪贴板中的任何内容。

<p align="center">
  <img src="../media/hostkey.png" alt="Ony 在信任一台机器的首个 SSH 主机密钥前进行询问" width="49%">
  <img src="../media/security.png" alt="Settings 的 Security 页面" width="40%">
</p>

## 密码管理器

连接可以从密码管理器而不是文件中获取密码；当连接本身没有用户名时，用户名也可以从中获取。它们在连接打开时读取，在连接建立后释放；文件只保存要读取哪个条目。

| 管理器 | Ony 如何读取 | 需要安装什么 |
|---|---|---|
| <img src="https://cdn.simpleicons.org/keepassxc" alt="KeePassXC" width="40" height="40"><br>**KeePass**（`.kdbx`，即 KeePassXC、KeePass 和 Strongbox 所用的格式） | 自行以只读方式打开数据库；无需运行任何程序 | 无 |
| <img src="https://cdn.simpleicons.org/1password" alt="1Password" width="40" height="40"><br>**1Password** | 通过 1Password 的命令行工具 `op`；1Password 会要求你用 Touch ID 允许 Ony 访问 | `brew install 1password-cli`，然后在 1Password 应用中打开 Settings › Developer › Integrate with 1Password CLI |
| <img src="https://cdn.simpleicons.org/bitwarden" alt="Bitwarden" width="40" height="40"><br>**Bitwarden**（bitwarden.com、bitwarden.eu、自建服务器、Vaultwarden） | 使用账户的个人 API 密钥登录，并像 Bitwarden 自己的应用那样用主密码自行解密密码库；包括组织中的项目 | 无 |
| <img src="https://cdn.simpleicons.org/passbolt" alt="Passbolt" width="40" height="40"><br>**Passbolt**（4 和 5） | 使用你的 OpenPGP 密钥（Passbolt 让你下载的恢复套件）登录你的服务器，并像 Passbolt 扩展那样用其口令解密；包括个人和共享的资源 | 无 |
| <img src="https://cdn.simpleicons.org/proton" alt="Proton" width="40" height="40"><br>**Proton Pass** | 通过 Proton 的命令行工具 pass-cli，因为 Proton 的登录流程无法由其他程序直接完成 | `brew install proton-pass-cli`，然后执行一次 `pass-cli login` |

**使用方法**

1. **设置账户，每个文件一次**（KeePass、Bitwarden 和 Passbolt）：打开 *File › Password
   Managers*，然后填写数据库及其主密码，或账户及其登录方式。文件会用自己的密钥封装保存这些信息。1Password 和 Proton Pass 无需在 Ony 中设置：登录它们各自的工具即可，Ony 不会在文件中保存它们的任何信息。
2. **为连接选择条目：** 在编辑器中，于 *Credentials › Password from* 选择管理器，然后点击
   *Choose…*。列表可搜索，并优先列出与连接的主机或名称相符的条目，因此条目无需有匹配的 URL。
3. **或在 Quick Connect 中：** 在登录步骤中，*Password from* 以同样方式选择条目，适用于 Connect 和 Save and Connect。
4. **连接。** 密码以及（在连接没有用户名时的）用户名都来自该条目。如果无法读取管理器，Ony 会说明原因，并提供重试或不使用它直接连接的选项。

1Password 引用的写法与 mRemoteNG 相同，因此同一个文件在两者中都能使用。上面的徽标是其各自所有者的商标，仅用于标明 Ony 支持的管理器（[Simple Icons](https://simpleicons.org)）；Ony 与它们均无关联。

## Tab Tab：连接切换器

<p align="center">
  <img src="../media/switcher.gif" alt="Tab Tab：输入以筛选，按 Enter 打开" width="85%">
</p>

在任何地方快速按**两次 Tab**，即使是在终端或远程桌面中，所有打开的标签页和文件中的所有连接都会以卡片形式出现。

- **输入以筛选。** 所有词都必须匹配，匹配范围包括名称、主机、用户、端口、协议和文件夹。以你输入内容开头的名称排在最前，匹配部分会高亮显示。
- **Enter** 切换到该标签页；如果连接尚未打开，则打开它。
- **类似 Alt-Tab。** 切换器打开时停在你上一次使用的标签页上，因此 Tab Tab Enter 可以在两个会话之间来回切换。
- **移动。** 方向键在卡片之间移动；Tab 和 Shift-Tab 也可以；Esc 关闭切换器。
- **设置。** 可以改为按三次 Tab 触发，也可以关闭。

在会话中同样有效的其他按键：**Ctrl-W** 关闭标签页，即使在终端中也是如此；**Ctrl-R** 重新连接已结束的会话，并在终端几秒钟没有回应你的输入时（网络中断、服务器卡死）提供重新连接的选项；而在终端正常回应时，
Ctrl-R 归终端自己使用（如 shell 的历史搜索）。两者都可以在 Settings 中更改。

## SQL 数据库

<p align="center">
  <img src="../media/sql-editor.gif" alt="输入查询并用 Cmd-Enter 运行" width="85%">
</p>

数据库连接会在独立的标签页中打开，无需安装其他客户端。

- **数据库引擎。**
  - SQL Server（tiberius）。
  - PostgreSQL（tokio-postgres）。
  - MySQL 和 MariaDB（`mysql` crate）。
  - Oracle（纯 Rust 的 thin 驱动，无需 Oracle 客户端；beta）。
  - SQLite（内置）。
- **SQL Server 命名实例。** 填写编辑器的 *Instance* 字段（或在 Quick Connect 中输入
  `server\INSTANCE`），Ony 会向服务器的 SQL Server Browser（UDP 1434）查询该实例的端口。端口保留为
  1433 或留空时会查询 Browser；其他端口则按原样使用。经由跳板机时，请直接填写实例的端口，因为 SSH 隧道无法承载 Browser 的 UDP 流量。
- **TLS。** 要求、优先或关闭；必要时可选择“信任服务器证书”，证书按上文所述进行固定。
- **经由跳板机。** 配置了跳板机的连接会通过 SSH 隧道到达其服务器，隧道由 Ony 为你建立和关闭。
- **编辑器。**
  - 每个连接可开多个查询标签页，带 SQL 语法高亮和行号。
  - 打开和保存 `.sql` 文件。
  - 你的查询会随连接保存，下次打开时仍在。
  - 输入时自动补全数据库、模式、表和列名。在点号之后，它会列出点号前那个名称内部的内容：`shop.` 列出
    `shop` 的表，`o.` 列出 `FROM orders o` 中称为 `o` 的那张表的列。
- **运行。**
  - **⌘↩**（或 Shift-↩）运行所选内容，未选择任何内容时运行整个标签页；**Esc** 停止运行。
  - SQL Server 批处理按 `GO` 拆分，Oracle 脚本按 SQL\*Plus 的方式拆分。
  - 行一到达就流式填入表格。返回多个结果的语句会为每个结果生成一个结果标签页，并显示耗时和行数。
- **复制与导出。** 右键点击某一行，可以复制指针下的值、该行，或连同列名的全部行，格式为制表符分隔的文本，粘贴到电子表格中会自动分列。*Export to CSV…* 把结果写入文件。
- **模式浏览器。** 数据库、模式、表和视图在你展开时加载；双击表可查看其前几行。
- **只读连接。** Ony 会在运行前读取 SQL，对于不是明显查询的语句会先询问你。PostgreSQL、MySQL、MariaDB、
  Oracle 和 SQLite 的会话还会在服务器端以只读方式打开。

## 网络扫描

<p align="center">
  <img src="../media/scan.gif" alt="在 Quick Connect 中输入一个网络，在对话框中选择 SSH2，找到五台服务器并添加到一个文件夹中" width="85%">
</p>

在 Quick Connect 中输入网络而不是主机，然后按 Return。Ony 会询问要查找哪种协议，然后在带进度条的对话框中扫描，找出有回应的主机并添加到你的文件中。

- **范围。** CIDR 网段（`10.0.0.0/24`）、简写范围（`10.0.0.5-20`）或完整范围（`10.0.0.5-10.0.1.9`），可附加 `:port`。仅限 IPv4，最多 4,096 个地址。
- **端口。** 你输入的端口，或所选协议的标准端口（RDP 3389、SSH 22、VNC 5900、HTTP 80、HTTPS 443、SQL Server 1433、PostgreSQL 5432、
  Oracle 1521、MySQL 3306、SMB 445）。
- **礼貌扫描。** 每个地址只建立一次普通的 TCP 连接，并立即关闭。不发送任何数据，不尝试任何凭据，也不需要任何特权。
- **结果。**
  - 每个有回应的地址都会立即成为一个连接，放进一个以该范围命名的新文件夹中，该文件夹位于列表顶部并处于展开状态，同时扫描继续进行。
  - 连接按反向 DNS 命名。没有反向 DNS 的 RDP 服务器则以其证书中的计算机名命名，该名称在登录前即可读取。
  - Stop 或 Escape 会提前结束扫描，并保留已找到的结果。对话框随后会告诉你有多少台回应，以及它们在哪个文件夹中。
  - 扫描需要一个可修改的文件；对话框会在开始前提示这一点。
- **速度。** 每次同时尝试十六个地址，超时 3 秒，因此扫描一个 /24 只需几秒钟。两者都可以在
  **Settings › Advanced** 中调整。

## SSH、SFTP 与终端

- **OpenSSH。** Ony 运行系统自带的 OpenSSH，因此你的 `~/.ssh/config`、agent 和密钥与在终端中的表现完全相同。
- **登录。** 每个连接可选：自动、密钥文件或 agent。密码由 Ony 的 askpass 代理从文件中取出作答，并与提问的机器相匹配。密钥口令可以保存在系统的密钥存储中。
- **跳板机。** 任何连接都可以串联经过其他连接，RDP、VNC 和数据库连接也通过隧道走同一条链路。
- **SFTP。** 一个双栏文件管理器，每一栏可以是本机、文件中的任意 SSH 连接或一个 SMB 共享：见
  [文件管理器：双栏中的 SFTP 与 SMB](#文件管理器双栏中的-sftp-与-smb)。
- **终端。** 基于 Alacritty 的引擎，具备：
  - 按词和按行选择、选中即复制、括号粘贴模式（bracketed paste），以及带 Copy 和 Paste 的右键菜单；
  - 嵌套标签页和分屏（见 [终端标签页与分屏](#终端标签页与分屏)）；
  - 鼠标报告和输入法（IME）；
  - 10,000 行回滚缓冲和缩放；
  - 六种配色主题；
  - 文字出现时的音效，以及生成式背景音乐，两者默认关闭，需手动开启（见 [终端声音](#终端声音)）。
- **SSH 密钥。** Ony 会生成 ed25519 密钥（口令绝不会出现在命令行中），并替你复制公钥。
- **导入 SSH 配置。** *File › Import SSH Configuration* 把 `~/.ssh/config`（连同其中的
  `Include`）转换为连接。密钥会一并导入，`ProxyJump` 会变成跳板机链。

### 终端标签页与分屏

<p align="center">
  <img src="../media/terminal-split.gif" alt="一个 shell 标签页先向右分屏，再向下分屏，然后新增第二个嵌套标签页" width="85%">
</p>

一个终端标签页（本地 shell、SSH 连接或外部工具）可以容纳不止一个终端：

- **New Terminal Tab**（新建终端标签页）会在其下添加一个嵌套标签页，显示在第二排标签中。这一排在有两个标签时出现，并带有用于再添加一个的 **+**。
- **Split Left、Right、Up 和 Down**（向左、右、上、下分屏）会把拥有键盘焦点的终端的一半划给该方向上的一个新终端。分屏还可以继续向任意方向再分。
- **每个新终端都是一个独立的会话，** 运行的是该标签页所运行的内容：另一个 shell，或对同一连接的又一次登录，其密码或密码管理器会重新读取。当 ssh 提问时，问题会标明是哪个连接，提问的窗格会被调到前面。Cancel 只会结束该窗格。
- **拖动分隔线**可调整大小，双击分隔线则重新均分空间。点击某个窗格，或用键盘在窗格之间移动，即可让它获得键盘焦点；获得焦点的窗格会显示轮廓。
- **关闭。** Close Tab 快捷键先关闭拥有键盘焦点的窗格，然后是只剩最后一个窗格的嵌套标签页，再然后是只剩最后一个终端的窗口标签页。Reconnect 只会重新启动已结束的那个窗格。
- **恢复。** 重新打开的标签页会带着其嵌套标签页和分屏一起恢复。在此之前的版本会把它们作为单个终端重新打开。
- 每个标签页最多 16 个终端。

| | macOS | Linux 和 Windows |
|---|---|---|
| New Terminal Tab | ⌘T | Ctrl+Shift+T |
| Split Right | ⌘D | Ctrl+Shift+D |
| Split Down | ⇧⌘D | Ctrl+Shift+E |
| Split Left、Split Up | 仅限菜单 | 仅限菜单 |
| 移到左侧、右侧、上方、下方的窗格 | ⌥⌘ 加方向键 | Ctrl+Alt 加方向键 |
| 下一个和上一个终端标签页 | ⌃Tab、⌃⇧Tab | Ctrl+Alt+PageDown、Ctrl+Alt+PageUp |
| Close Pane | Close Tab 快捷键 | Close Tab 快捷键 |

这些命令也在 **View** 菜单和终端的右键菜单中，所有快捷键都可以在 **Settings › General** 中更改。

<p align="center">
  <img src="../media/terminal-split.png" alt="一个带有两个嵌套标签页的 shell 标签页：左侧是部署日志，右上是服务器列表，右下是文件列表" width="85%">
</p>

### 终端声音

终端可以发出像老式计算机工作时那样的声音。两部分功能默认都关闭，需在
**Settings › Terminal › Sound** 中开启；所有声音都由 Ony 在播放时实时生成：没有任何声音文件，也不会通过网络传输任何内容。

<p align="center">
  <a href="../media/terminal-sound.mp4"><img src="../media/terminal-sound.png" alt="一个 shell 标签页输出启动信息和目录列表，先是只有音效，然后加上背景音乐" width="85%"></a>
</p>
<p align="center"><em>点击图片观看带声音的视频。先是只有音效：启动信息每出现一个字符就发出一声滴答，每换一行就发出一声哔音，而打字是无声的。然后开启背景音乐，使用 Focus 情绪，伴着同样的输出，以及一段刷屏般涌出、最后以响铃结束的构建日志。</em></p>

- **音效。** 每个字符出现时一声滴答，每换一行一声哔音，响铃时一声钟鸣。三种风格：*Chip*（方波，默认）、
  *Soft* 和 *Typewriter*。
- **响的是程序输出，而不是你的输入。** 你敲的键不会发声，它们的回显也不会，即 shell 或服务器在你输入时回显的字符：只有程序输出的内容会滴答作响，也只有它输出的新行会发出哔音。超过一秒还没出现的回显将不再等待。
- **刷屏时依然悦耳。** 每秒最多播放 24 声滴答；当程序输出得比这更快时，比如 `cat` 一个大文件，滴答声会放慢到每秒 8 声，直到输出停止。
- **背景音乐，** 边播放边生成，有三种情绪：*Calm*、*Focus* 和 *Night*。文字大量涌入时音乐会变得更加繁密，安静半分钟后会逐渐淡成一层铺底音色。每首曲子都源自一个数字，即它的 **seed**（种子），显示在 Settings 中：**New seed** 会另选一个，音乐随即改变；**Play** 让你在屏幕上没有终端时也能在那里试听。种子会被保存，因此下次播放的是同一首曲子。
- **只有屏幕上的终端会发声，** 且仅限最前面的窗口（Settings 中可以允许 Ony 的任意窗口发声）。后台标签页、已锁定的窗口以及 RDP、VNC 和 Web 标签页都是静音的；切换到其他类型的标签页时，音乐会淡出。
- **静音连接。** 可以在编辑器中把某个连接或文件夹设为 *Silent*，比如存放生产服务器的文件夹。文件只能设置静音：它无法开启声音。
- **Mute**（静音）位于 View 菜单中，macOS 上为 ⇧⌘M，其他系统上为 Ctrl+Shift+Alt+M。

声音通过系统的默认输出播放：CoreAudio、WASAPI，在 Linux 上为 ALSA
（PulseAudio 和 PipeWire 通过它们的 ALSA 插件）。两项设置都关闭时，Ony 根本不会打开任何音频设备。

## 文件管理器：双栏中的 SFTP 与 SMB

<p align="center">
  <img src="../media/sftp-copy.gif" alt="文件管理器中并排显示两台服务器；F5 经由本机把一个 180 MB 的备份从 web-01 复制到 web-02" width="85%">
</p>

在 SSH 连接上选择 *Transfer files (SFTP)*，会打开一个 Norton Commander 风格的文件管理器：两个并排的窗格，用键盘操作，在两个窗格之间复制文件。连接在左侧，本机在右侧，每个窗格的标题栏可以更改它显示的内容。

- **任一窗格都可以显示任意位置。** 本机、文件中的任意 SSH 连接，或一个 SMB 共享（见 [SMB 文件共享](#smb-文件共享)），在窗格标题栏中选择（Alt-F1、Alt-F2）。因此文件可以上传、下载、在一台服务器的两个文件夹之间传输，还可以**从一台服务器传到另一台**。
- **服务器到服务器，经由本机。** 数据从一台服务器读取，经过本机的内存（绝不经过磁盘）写入另一台，每次只占用几 MB。两台服务器之间无需互通或互相信任，可以位于不同的跳板机之后，也不会被转发任何凭据或 agent。状态行会显示 *through this computer*（经由本机）以及速度，因此所需时间不会出乎意料。在同一台服务器内的移动只是重命名，不会移动任何数据。
- **与终端相同的 SSH。** Ony 以 SFTP 子系统运行系统的 `ssh`，因此密钥、agent、跳板机、Ony 的已知主机、主机密钥提问和存储的密码，都与在 SSH 标签页中的表现完全相同。无需另外配置任何 SSH 库。

<p align="center">
  <img src="../media/sftp-conflict.png" alt="复制时发现 index.html 已存在，于是询问：Replace、Skip、Keep both 或 Cancel all，并显示双方的大小和日期" width="85%">
</p>

**不会丢失数据的传输**

- **先写在旁边，再重命名。** 文件先以 `.<name>.<number>.ony-part` 的名称写在目标位置旁边，完成后再重命名，因此中断的复制绝不会以真实文件名留下半个文件。
- **断点续传。** 中断的复制会在源文件未改动时，从其 `.ony-part` 接着进行，并会先确认那里已有的内容确实是当初写入的内容。
- **先询问，不直接覆盖。** 目标位置已存在同名文件时，会在窗格下方的一条提示栏中询问：Replace、Skip、
  Keep both 或 Cancel all，并显示双方的大小和日期，还有 *For all like this*（对所有同类情况应用）。在此期间可以继续浏览，标签页标题会显示正在等待。
- **移动时保留原件，** 直到副本完成且大小一致；通过两个连接访问到的同一个文件会被识别出来，以免移动时将其删除。
- **失败集中汇总。** 一个文件失败不会中止其余文件；失败项会在最后列出，并提供 Try again。在目标支持的情况下，会保留时间和权限。
- **不信任来自服务器的文件名。** 包含 `/` 或为 `..` 的名称会被拒绝，因此任何服务器都无法让下载写到其文件夹之外；在递归复制或删除时也绝不跟随符号链接。

**按键**

| 按键 | 作用 |
|---|---|
| Ctrl-Left / Ctrl-Right（Mac 上为 Cmd） | 左 / 右窗格 |
| Return、Backspace | 打开文件夹、返回上级文件夹 |
| Insert 或 Space；`+`、`-`、`*` | 标记并下移；按模式标记或取消标记、反选 |
| 字母 | 跳到以这些字母开头的名称 |
| F5 / F6（Cmd-5 / Cmd-6） | 复制 / 移动到另一窗格；在同一文件夹内按 F6 为重命名 |
| Shift-F6 | 重命名 |
| F7 / F8 或 Delete | 新建文件夹 / 删除（始终询问，并显示数量） |
| F9（Cmd-9） | 菜单：排序、隐藏文件、转到文件夹、复制路径、交换窗格 |
| F10 | 关闭标签页 |
| Alt-F1 / Alt-F2 | 左 / 右窗格显示的内容 |
| Alt-1 … Alt-4、Alt-0 | 回答复制时的提问 / 对所有同类情况应用 |
| Ctrl-R / Ctrl-U（Mac 上为 Cmd） | 重新读取文件夹或重新连接 / 交换窗格 |

所有操作也都可以用鼠标完成：底部的栏由按钮组成，行有右键菜单，点击列标题可排序。**拖放**即复制，可以在两个窗格之间，也可以从 Finder 拖入窗格；拖放到某个文件夹的行上会放入该文件夹。Tab 的含义保持不变：在这里和其他地方一样，Tab Tab 会打开[连接切换器](#tab-tab连接切换器)。

不包括：查看或编辑文件、更改权限、FTP、SCP，以及文件夹同步。

## SMB 文件共享

<p align="center">
  <img src="../media/smb-copy.gif" alt="左侧是一台 NAS 的 Projects 共享，右侧是通过 SFTP 连接的服务器；F5 经由本机把一个 46 MB 的发布包从共享复制到服务器" width="85%">
</p>

**SMB** 连接会在同一个双栏[文件管理器](#文件管理器双栏中的-sftp-与-smb)中打开 Windows 共享、Samba 服务器和 NAS 设备，按键相同，传输同样谨慎。任一窗格都可以显示它，与本机、SSH 服务器或另一个共享并排，因此一个发布包只需按一次 F5，就能经由本机从 NAS 传到服务器。

- **共享即文件夹。** SMB 窗格的顶层列出服务器的共享（隐藏的 `$` 共享除外），每个共享都可以像文件夹一样打开。连接可以直接从某个共享及其中的某个文件夹开始，这在编辑器中设置（其中的 **List shares…** 会向服务器查询共享列表），或在 Quick Connect 中输入：`smb://nas-01/Projects/2026` 或
  `\\nas-01\Projects`。
- **要么加密，要么拒绝。** Ony 支持 SMB 2 和 3，并始终签名。默认情况下它**要求 SMB 3 加密**，不会打开未加密的共享，而很多家用 NAS 设备恰恰没有加密。*Prefer* 仍会打开，并在窗格底部注明 *Not
  encrypted*；*Off* 则不做任何要求。
- **登录。** 用户名、密码和域，来自文件或[密码管理器](#密码管理器)，与任何连接一样。文件中缺少的密码会在标签页中询问。访客和匿名访问会被拒绝，以免把一台谁都放行的服务器误认为是认识你的服务器。
- **SMB 证明不了什么。** 它使用 NTLM 登录，而 NTLM 无法证明服务器的身份：任何在该地址上应答的一方都会收到一个响应，可以离线攻击以破解密码。编辑器中会说明这一点；请只对你信任的服务器和网络使用 SMB。
- **文件名。** Windows 无法容纳的名称，比如 `a:b` 或 `what?`，会用 macOS 为这类字符所用的私用区字符发送，
  Mac 以及为 Mac 配置的 Samba 服务器会按原样显示它们。
- **无需辅助程序。** SMB 由 Rust 实现，使用 [smb2](https://crates.io/crates/smb2) 库；不挂载任何东西，也不需要 `smbclient` 或系统共享。

<p align="center">
  <img src="../media/smb-panes.png" alt="左侧窗格是 nas-01 的 Projects 共享，右侧是通过 SFTP 连接的 web-01 的主文件夹" width="49%">
  <img src="../media/smb-editor.png" alt="SMB 连接的编辑器：主机、端口、共享、文件夹、List shares…、设为 Required 的 Encryption 选择器，以及关于 NTLM 的说明" width="49%">
</p>

扫描器会像发现其他服务一样，在 445 端口上发现 SMB 服务器（见
[网络扫描](#网络扫描)）。不包括：SMB 1、Kerberos 登录、指向其他服务器的 DFS 链接，以及在系统中挂载共享。

## 远程桌面：RDP 与 VNC

- **RDP** 运行在 FreeRDP 3 上，使用的是 mRemoteNXT 所用的引擎。
  - **显示。** 桌面适应面板并跟随其大小变化，也可以固定大小或缩放，均为 Retina 分辨率。每个连接或文件夹都可以在其 *RDP display* 页面上设置 mRemoteNG 的色深和视觉开关（位图缓存、字体平滑、壁纸、主题、桌面合成），在观感和带宽之间取舍。15 位和 16 位色（mRemoteNG 的默认值）会以 32 位连接，除非 Settings 中指定使用它们。
  - **重定向。** 在 *RDP local resources* 页面上：把这台 Mac 的一个文件夹共享为驱动器，以及剪贴板，它可以双向传输文本和图片（复制的密码除外），并可按连接关闭。声音可按连接设置为在本机播放、留在远程计算机上（远程计算机保留自己的输出设备），或完全不传输。
  - **网络。** RD Gateway，以及自动重连。
  - **证书。** 询问、严格或接受，并记住指纹。
  - **保持远程唤醒。** 防止你离开期间会话因空闲而断开。
- **VNC** 运行在 LibVNCClient 上。
  - **登录方式。** VNC 密码、Apple、UltraVNC MS-Logon II，以及带 TLS 的 VeNCrypt（TLSPlain
    仅限经由 SSH 跳板机时使用）。
  - **显示与输入。** 缩放或 1:1、仅查看、剪贴板文本，以及 Ctrl-Alt-Del。

## Web 界面：HTTP 与 HTTPS

路由器页面、仪表盘和设备控制台会在标签页中打开，使用系统自带的 Web 视图（macOS 上为 WKWebView，Windows 上为 WebView2），带有后退、前进、重新加载和“在浏览器中打开”。

- **登录。** 存储的用户名和密码可用于应答 HTTP Basic、Digest 和 NTLM 认证，并填写第一个登录表单。Ony 从不替你提交表单，而且只在连接自己的主机上填写。
- **自签名证书。** 每个主机由你按指纹决定一次，证书变化时会再次询问。页面被转到的主机同样如此，比如 vCenter
  会把一个地址转到其完整名称；来自其他地方的图片和脚本只经过系统自身的检查。
- **Cookie。** 按连接文件保存；Quick Connect 打开的页面不保存任何 Cookie。

## Quick Connect

没有标签页需要重新打开的窗口启动时，键盘焦点位于 Quick Connect 中；在输入文件的密码之后也是如此。输入
`[protocol://][user@]host[:port]` 并按 Return；如果输入的是网络，则会扫描它（见 [网络扫描](#网络扫描)）。鼠标悬停在输入框上会概述这些内容，以及打开连接切换器需要按几次 Tab。

1. **协议。** Ony 会询问要使用的协议，初始选项为标准端口所指向的协议（`:5432` 即 PostgreSQL）、以前对该地址使用过的协议，或上一次使用的协议。写明协议前缀则跳过此问题：`ssh`、`rdp`、`vnc`、`http`、`https`、
   `mssql`、`postgres`、`mysql`（或 `mariadb`）、`oracle` 和 `smb`（或 `cifs`）。路径指定数据库，对 SMB
   而言则指定共享和文件夹；Windows 路径 `\\nas-01\Projects` 本身即视为 SMB。
2. **登录。** 显示该协议登录所需的字段：用户名和密码；RDP 和 SMB 的域，以及 SMB 的共享；SQL Server、
   PostgreSQL、Oracle 和 MySQL 的数据库；SSH 的登录方式（自动、密码、密钥文件或 agent）和密钥文件。
   **Advanced** 包含端口以及最常更改的设置：RDP 的颜色和剪贴板、VNC 的仅查看、数据库的 TLS
   和是否信任服务器证书。**Password from** 从[密码管理器](#密码管理器)条目中获取密码，无需手动输入。
3. **Connect 或 Save and Connect。** Connect 不会把连接保存到你的文件中。Save and
   Connect 会先把它（连同密码）放进所选文件夹，然后从那里打开；这需要一个可修改的文件。

最近的 20 个地址会连同其协议一起被记住。用 Connect 建立的连接之后仍可保存：
*File › Save Current Tab as Connection…*，或右键点击其标签页，会把它放进所选文件夹，并打开编辑器让你命名。

## 组织连接

- **每个连接文件对应一个窗口。** 文件夹沿树向下继承设置；标签页可以分组放入面板。
- **整理。** 拖放、多选、复制、创建副本，以及按名称或地址排序。
- **图标与颜色。** 每个连接或文件夹都可以从 69 个单色图标中选一个，并拥有自己的颜色，可从调色板、十六进制值或滑块设置，并可一次应用到多行。
- **编辑器。** 更改会立即作用于已打开的标签页；会话受影响的标签页会提供重新连接的选项。
- **外部工具。** 命令行可使用 `%Host%`、`%Username%`、`%Port%` 及其他宏，其值以环境变量的形式传给命令，绝不作为 shell 文本（见“安全”一节）。密码通过环境传递，绝不出现在命令行中。
- **恢复。** 窗口和标签页会回到原来的位置；Ony 会自动保存，并保留带编号的备份。
- **语言。** 英语、捷克语、法语、波兰语、葡萄牙语（巴西）、罗马尼亚语和土耳其语。

## 团队工作区

团队可以共享连接文件并保持同步。Git 同步是实现这一点的第一种方式，无需运行任何新服务；更多协作方式正在开发中。

### Git 同步

保存在带有远程仓库的 Git 工作副本中的连接文件，会在工具栏中获得一个 **Sync** 按钮。

<p align="center">
  <img src="../media/git-sync-menu.png" alt="工具栏中的 Sync 按钮及其菜单：Sync now、Sync by hand，或每 5、15、30 分钟" width="49%">
  <img src="../media/git-sync-conflict.png" alt="文件在本地和远程都被修改：Ony 询问是保留你的版本还是采用对方的版本" width="49%">
</p>

- **何时同步。** 手动，或每 5、15 或 30 分钟，在按钮旁的菜单中选择。这是这台计算机针对该文件的选择；文件本身不会改变。
- **一次同步做了什么。** 它会保存、只提交该文件而不提交其他任何内容（工作副本中的其他更改仍归你处理）、拉取并推送。来自远程的内容会立即读入，已打开的标签页和文件夹保持原样。
- **双方都改动时。** Ony 会询问：保留你的版本，还是采用对方的版本。另一个版本仍保留在 Git 历史中。Ony 从不合并两者，因为 `.ony` 文件是整体签名的。
- **登录。** 通过你自己的 `git` 及其配置：SSH 密钥和 agent、凭据助手。不会在终端中提问；同步失败时会在窗口中说明原因。
- **密码。** 每个人都需要该文件的主密码，或者团队改用[密码管理器](#密码管理器)，而不是把密码存储在文件中。
- **备份。** Ony 把备份保存在文件旁边的 `backups/` 中：请把它加入 `.gitignore`。

## 速度与内存

- **原生代码。** 除 FreeRDP 和 LibVNCClient 这两个 C 引擎外，Ony 全部是原生 Rust 代码。其界面通过 GPUI
  由 GPU 绘制。
- **不捆绑浏览器引擎。** Web 标签页使用系统的 Web 视图。
- **不占用界面线程。** 远程桌面只保留最新的一帧，因此慢速网络绝不会让画面排队积压。每个数据库会话都在自己的线程上运行，并以流式方式返回行。
- **小巧。** 打开四个 SSH 会话和一个数据库标签页时，Ony 的发布版本在 macOS 上的物理内存占用约为 70 MB。

## 平台

| | macOS | Linux | Windows |
|---|---|---|---|
| 状态 | 主要平台：已签名、已公证的 DMG | 可构建并运行 | 可构建并运行，已测试；MSI 尚未进行代码签名 |
| SSH、SFTP、终端、数据库 | ✓ | ✓ | ✓ |
| RDP | ✓ | ✓，暂不支持剪贴板 | ✓ |
| VNC | ✓ | 未测试 | ✓ |
| HTTP/HTTPS | ✓ WKWebView | 暂不支持 | ✓ WebView2 |
| SMB 文件共享 | ✓ | 未测试 | 未测试 |
| 团队工作区：Git 同步 | ✓ | ✓ | ✓ |
| Touch ID、锁屏检测 | ✓ | — | — |
| 更新 | Sparkle | 包管理器 | WinSparkle |

macOS 版本需要 Apple silicon 上的 macOS 26 或更新版本。在 Linux 上，哪些功能可用、哪些尚缺，见
[docs/LINUX_SUPPORT.md](../LINUX_SUPPORT.md)。

## Ony 与同类工具对比

Ony 的密码库采用 Argon2id 加 AES-256-GCM 或 ChaCha20-Poly1305，支持整文件加密和签名保存；它可以打开
SQL Server、PostgreSQL、MySQL、MariaDB、Oracle 和 SQLite；在防范恶意服务器方面，它固定主机密钥和证书，从不把宏作为 shell 文本执行，对剪贴板和屏幕捕获隐藏敏感内容，并会自动锁定。

**安全**

| 应用 | 有文档说明的密码库 | 数据库 | 防范恶意服务器 |
|---|---|---|---|
| **Ony** | **是** | **是：** 6 种引擎 | **是** |
| Remote Desktop Manager | 是 | 否 | 未说明 |
| Royal TS / TSX | 部分 | 否 | 未说明 |
| Termius | 是 | 否 | 未说明 |
| mRemoteNG | 否 | 否 | 未说明 |
| MobaXterm | 否 | 否 | 未说明 |
| SecureCRT | 否 | 否 | 未说明 |
| XPipe | 是 | 否 | 未说明 |
| Electerm | 否 | 否 | 未说明 |
| Remmina | 否 | 否 | SSH 主机密钥检查 |
| 1Remote | 否：密码仅做混淆 | 否 | 未说明 |
| Tabby | 否 | 否 | 未说明 |
| Apache Guacamole | 服务器端 | 否 | 未说明 |
| Teleport | 不存储任何机密 | 是，作为访问平台 | 短期证书 |

**覆盖范围**

| 应用 | 系统 | 协议 | 许可证 | 企业支持 | 团队工作区 |
|---|---|---|---|---|---|
| **Ony** | Win、Mac、Linux | SSH、SFTP、SMB、RDP、VNC、SQL、HTTP | GPL-2.0-or-later | **是**（Sceptive） | **是：** Git 同步，通过你自己的 Git |
| Remote Desktop Manager | Win、Mac、Linux、手机 | RDP、SSH、VNC、HTTP、SFTP、K8s | 闭源 | 是（Devolutions） | 付费：Devolutions Server、Hub 或 SQL Server |
| Royal TS / TSX | Win、Mac、手机 | RDP、SSH、Telnet、VNC、HTTP、SFTP | 闭源 | 是（Royal Apps） | 共享文件并合并；或 Royal Server |
| Termius | Win、Mac、Linux、手机 | SSH、SFTP、Telnet | 闭源 | 是（Termius Corporation） | 付费：Termius 云端的团队密码库 |
| mRemoteNG | Win | RDP、VNC、SSH、Telnet、HTTP | GPL-2.0 | 否（社区） | 共享的 SQL 数据库，beta 阶段 |
| MobaXterm | Win | SSH、SFTP、Telnet、RDP、VNC | 闭源 | 是（Mobatek） | 共享的会话文件 |
| SecureCRT | Win、Mac、Linux | SSH、Telnet、SFTP、RDP | 闭源 | 是（VanDyke Software） | 未内置：共享的配置文件夹 |
| XPipe | Win、Mac、Linux | SSH、RDP、VNC、K8s | 开放核心，Apache-2.0 | 是（XPipe UG） | 付费：放在你自己 Git 中的团队密码库 |
| Electerm | Win、Mac、Linux、手机、Web | SSH、SFTP、Telnet、RDP、VNC、HTTP | MIT | 否（社区） | 否：仅限单人同步 |
| Remmina | Linux | RDP、VNC、SSH、SFTP、HTTP | GPL-2.0-or-later | 否（社区） | 否 |
| 1Remote | Win | RDP、SSH、VNC、Telnet、SFTP | GPL-3.0 | 否（社区） | 共享的 MySQL 或 PostgreSQL 数据库 |
| Tabby | Win、Mac、Linux、Web | SSH、SFTP、Telnet | MIT | 否（社区） | 否：仅限单人同步 |
| Apache Guacamole | Web（自托管） | RDP、VNC、SSH、Telnet、K8s、SFTP | Apache-2.0 | 否（社区） | 服务器端，按用户和组 |
| Teleport | Win、Mac、Linux、Web | SSH、RDP、K8s、SQL、HTTP | AGPL-3.0 源代码，商业二进制版本 | 是（Gravitational） | 是：通过角色授予访问权限 |

每个同类产品的数据均来自其官网、文档、价格页面或代码仓库，查阅于 2026 年 12 月 18 日，其中 *团队工作区*
一栏查阅于 2026 年 12 月 29 日。*未说明* 表示这些页面没有提及，并不代表该应用没有此类防护。*企业支持* 表示由一家公司开发并销售该应用。*团队工作区* 表示多人共享同一组连接；*付费* 表示只有付费方案才提供。Ony 的不足之处：没有手机应用，没有按角色授权访问的团队密码库，也不支持 Telnet 或串口。

## 从 mRemoteNG 或 mRemoteNXT 迁移

Ony 与它们不向后兼容，但可以把你的连接迁移过来：

- **在 Ony 中打开你的 `confCons.xml`。** 可以读取 schema 2.5 到 2.9 的 mRemoteNG 和 mRemoteNXT 文件，包括其中加密的密码（AES-GCM，以及 1.75 及更早版本的 AES-CBC）。
- **在其旁边创建一个 `.ony`。** Ony 把文件转换为 `<name>.ony`，此后就在该文件上工作。
  `confCons.xml` 永远不会被写入，因此 mRemoteNG 可以继续使用它。
- **内置密码。** 仅受 mRemoteNG 内置密码保护的文件会以只读方式打开，直到你为它设置一个专属主密码。
- **加密。** 导入的文件会保留 mRemoteNG 的 PBKDF2 密钥派生方式，直到你在 *File › Change encryption…*
  中选择 Argon2id。

## 连接文件

`.ony` 文件包含与 `confCons.xml` 相同的树结构，以 YAML 写成，因此可以阅读、手工编辑，并在 diff 中审阅。其中的密码保持加密，最后一行是它的签名。格式规范见 [docs/ONY_FORMAT.md](../ONY_FORMAT.md)。

不带路径启动时，Ony 会打开其配置文件夹中的 `connections.ony`。如果没有，则打开那里的 `confCons.xml`；如果仍没有，则创建一个空的 `connections.ony`，并生成一个新的随机主密码：

| 操作系统 | 文件夹 |
|---|---|
| macOS | `~/Library/Application Support/Ony` |
| Windows | `%APPDATA%\Ony` |
| Linux 及其他 | `$XDG_CONFIG_HOME/ony`，或 `~/.config/ony` |

该文件夹仅你本人可访问（0700），文件也是如此（0600）。`ONY_PASSWORD` 可直接提供主密码而不必询问。
`ONY_TEST_PROFILE=<folder>` 会把所有内容（包括机密）移到该文件夹中，用于测试。

## 构建与测试

构建在目标机器本身上进行，使用 `scripts/build.sh`（macOS、Linux，或 Windows 上的
Git Bash/MSYS2）。它为本机构建，并把二进制文件和一个 `BUILDINFO` 文件放到
`dist/<target>/` 中：

```bash
scripts/build.sh                 # release build
scripts/build.sh --test          # plus format check, clippy and all tests
scripts/build.sh --test-servers  # --test, with database, SFTP and VNC servers in Docker
scripts/build.sh --debug         # debug build
scripts/build.sh --package       # plus the packages for this OS, in dist/
scripts/build.sh --help          # all options
```

在 Windows 上，`scripts\build.ps1` 可以从 PowerShell 或 cmd 运行同一个 `build.sh`，选项相同，运行在
Git for Windows 的 bash 中（或 MSYS2 的 bash，绝不能是 WSL 的）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 --debug --test
```

打包：

- `scripts/package-macos.sh`：.app 和 DMG；Developer ID 签名、公证、Sparkle。
- `scripts/package-windows.ps1`：通过 cargo-wix 生成 MSI；Authenticode、WinSparkle。
- `scripts/package-linux.sh`：AppImage、.deb、.rpm、Arch 软件包和 Flatpak。

它们从环境中读取签名和更新相关设置；这些设置列在每个脚本的开头。macOS 版本用 `scripts/release-macos.sh`
发布，见 [docs/MACOS_RELEASE.md](../MACOS_RELEASE.md)；Windows 版本用
`scripts/release_windows.ps1` 发布，见 [docs/WINDOWS_RELEASE.md](../WINDOWS_RELEASE.md)；
Linux 版本（未签名）用 `scripts/release-linux.sh` 发布，见
[docs/LINUX_RELEASE.md](../LINUX_RELEASE.md)。

每个打包脚本都会先检查 `dist/` 中是否有当前代码的发布构建，没有则先构建一个（`scripts/ensure-build.sh`）。应用图标由 `scripts/make-icons.sh` 从 `packaging/icon/source.jpg` 生成。

版本均已固定：Rust 版本在 `rust-toolchain.toml` 中，库版本在根目录的 `Cargo.toml`
和 `Cargo.lock` 中。系统前置依赖见 [build/deps.env](../../build/deps.env)：
- **macOS：** 完整的 Xcode 及其 Metal 工具链。
- **Windows：** MSVC 和 WebView2 Runtime。
- **Linux：** GPUI 所链接的库（xkbcommon、Wayland、X11/xcb、Vulkan loader、fontconfig、
  freetype）。

`scripts/install-deps.sh --check` 会报告缺少哪些依赖，`scripts/build.sh
--install-deps` 会安装 Linux 软件包。

模糊测试（`tests/mutation.rs`）使用固定的种子。`ONY_FUZZ_SEED=random` 会尝试一个新种子，
`ONY_FUZZ_ROUNDS` 设置输入的数量；测试失败时会打印种子和输入。

开发计划见 [docs/ONY_DEVPLAN.md](../ONY_DEVPLAN.md)。

## 许可证

GPL-2.0-or-later；见 [LICENSE](../../LICENSE) 和 [NOTICE](../../NOTICE)。

界面和终端使用内置的 IBM Plex Mono 字体，采用 SIL Open Font License
1.1 许可：见 [crates/ony-app/fonts](../../crates/ony-app/fonts/README.md)。主题为 Tokyo Night，随系统显示深色或浅色，配色来自 enkia 的 Tokyo Night（MIT）。

## 关于 Sceptive

<a href="https://www.sceptive.com/">
  <img src="../sceptive/logo-on-white.png" alt="Sceptive" height="61">
</a>

Ony 由 [**Sceptive LLC**](https://www.sceptive.com/) 开发。Sceptive 通过全球网络防御网格、后量子密码学以及实战中的安全专业经验，帮助各类组织和企业增强网络韧性。

| | |
|---|---|
| 电子邮件 | [support@sceptive.com](mailto:support@sceptive.com) |
| LinkedIn | [linkedin.com/company/sceptive](https://www.linkedin.com/company/sceptive/) |
| 网站 | [sceptive.com](https://www.sceptive.com/) |
