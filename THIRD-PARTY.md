# 第三方参考与致谢

本仓库是独立实现：协议细节来自对官方 App（7.4.20 / 7.4.21）的逆向与真机实测，
方法与证据记在 `docs/notes/REVERSE-BASELINE.md`、`docs/notes/FRIDADUMP-7420-CHECK.md`。
下面这些公开项目提供过参考，按它们各自的许可在这里署名。

## NekoSportsWorldTool

- 作者：[YanamiNeko](https://github.com/YanamiNeko)
- 仓库：https://github.com/YanamiNeko/NekoSportsWorldTool
- 许可：CC BY-NC 4.0（署名—非商业性使用 4.0 国际）

参考范围：

1. **协议事实**（不是代码）：`sportType` 的取值含义（4 = 自由跑、6 = 户外跑）、
   `runMode=2` 无时段限制且 `geoFence=null`、部分错误码的语义。这类事实来自它公开的
   实测记录，本仓库在自己的账号上复测后才写进代码，依据见 README「户外跑」一节。
2. **模块设计**：`src/api/cheat.rs`（违规名单自查）与 `src/api/guard.rs`（提交台账）
   的**结构**参照了它的 `api/cheat.rs` 与 `api/submission_guard.rs`，包括四态判定、
   「缺字段不等于清白」、预写日志（pending → accepted/rejected）这几条设计决定。
   实现按本仓库的错误模型（`ErrorKind`）与测试规范重写，没有直接复用其源码。

本仓库免费分发、不做商业用途，符合 CC BY-NC 4.0 的非商业条款。若原作者认为上述
模块仍构成演绎作品，请指出具体文件与函数：我们会按 CC BY-NC 4.0 补全署名，或者
把这些模块按原设计重写一遍——两种处理都接受。

## Leaflet

- 项目：https://leafletjs.com
- 版本：1.9.4
- 许可：BSD-2-Clause（许可证全文 `src/web/frontend/vendor/leaflet/LICENSE`）

随二进制分发（`/vendor/leaflet/…` 静态路由），不再从 CDN 拉取——外链被拦时
控制台会整页静默失效（#86）。
