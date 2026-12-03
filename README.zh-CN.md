<div align="center">

<img src="docs/assets/gaius-icon.svg" alt="Gaius" width="96" height="96">

# Gaius（简体中文）

[English](README.md) · [贡献指南](CONTRIBUTING.md) · [免责声明](DISCLAIMER.md)

</div>

> **Gaius 不是 Minecraft 官方产品，未经 Mojang 或 Microsoft 认可，也与其无关。**
> 你必须拥有 Minecraft: Java Edition 并遵守
> [Minecraft EULA](https://www.minecraft.net/eula)。本仓库不包含游戏代码、游戏
> 文件或构建，Gaius 也不提供下载。部分构建工具可直接从上游获取所需输入。
> 详见[免责声明](DISCLAIMER.md)。

Gaius 是兼容 Minecraft: Java Edition 26.3、26.2 和 1.21.11 的非官方浏览器客户端
（WebAssembly + WebGPU，WebGL2 回退，仅支持 Chrome）。本仓库包含 Gaius 自己的源码、
**Gaius 补丁工具**（Patcher）和 issue 追踪。源码对应 Gaius v0.4.0-pre.6。

## 补丁工具

补丁工具从你自己的启动器安装中读取官方游戏文件，逐个校验 SHA-1，打上 Gaius 的
补丁并编译成浏览器版本，全部在你的电脑上完成。它从不下载游戏，生成的构建只供你
本人使用。先在官方启动器中安装并启动一次对应版本；读取任何游戏文件之前，补丁
工具会要求你接受[使用条款](patcher/TERMS.md)。**请不要分享、上传或托管你的构建。**
完整说明见 [patcher/README.md](patcher/README.md)（英文）。

### 准备本地元数据

公开导出不含 `port/native/kernel-mirror.toml` 等本地元数据。将
`GAIUS_LOCAL_METADATA_DIR` 设为源码树和构建输出之外的绝对目录；缺少镜像 TOML 且
未设置该变量时，Patcher 会停止构建。
[`patcher/local-metadata.lock`](patcher/local-metadata.lock) 锁定三版 WasmGC 所需的
20 项 SHA-256：镜像 TOML、`patcher/asset-selection.json`、三个版本各自的
`kernel-mirror.lock`、`patch-manifest.js.json`、`patch-manifest.wasmgc.json`、
`spi.fingerprint` 和 `usage.lock`，以及 `apps/bridge/protocols/` 下的
`777.json`（26.3）、`776.json`（26.2）、`774.json`（1.21.11）。

按[英文构建步骤](README.md#prepare-the-local-metadata)，使用锁定的工具、合法的本机
客户端和服务端输入、官方资产索引，以及 1.21.11 的本地重映射输入，运行
`patcher/tools/local-metadata.py` 的 `assets`、`profiles`、`kernel`、`patchkit`、
`protocols`，最后运行 `verify --out "$GAIUS_LOCAL_METADATA_DIR"`。不要为通过校验而改动锁。
运行自建脚本时保留该变量；legacy JS 的单独 pin 不属于这条 WasmGC 流程。

[本地桥接配方](patcher/recipes/README.md#local-bridge-generation)是另一道构建步骤：
`BrowserBridges` 从本机准备好的客户端生成光照桥接和相关 overlay 类，构建校验八个类的
哈希后才写入；启用字形表时，WasmGC 打包使用 `UnihexTableBuilder` 从本机客户端和已校验的
字体 ZIP 生成。两种 Gaius 生成器均在源码树中，公开树不提供原版文件、映射、资产或生成产物。

## Issue

- **问题反馈**、**功能建议**，以及置顶 *Progress updates* issue 中的**开发进度**。
- 请不要发布游戏文件、构建、反编译的游戏代码或它们的链接，也不要索要或提供构建。
  发帖前请阅读 [issue 规范](CONTRIBUTING.md)。

## 许可

Gaius 自己的代码使用 MIT 许可证（见 [LICENSE](LICENSE)）。权利人联系方式见
[免责声明](DISCLAIMER.md#rights-holders)。
