# 致谢

pace-forge 不是我一个人写出来的。协议结论、轨迹模型和控制台，相当一部分来自别人的代码、issue 和真机样本——而真机样本恰恰是最难得的：没有它们，`docs/` 里那些「现行结论」只能算推测。

## 代码

[@heimenkyou](https://github.com/heimenkyou) 是项目之外出力最多的人。控制台的响应式重构、浅色主题、会话改成单一来源、`device_id` 在登录和提交之间统一、`submit.rs` 和 `flow.rs` 各自拆成模块，这些结构上的活儿大半是他干的；控制台里的定时计划与一键分散排程也是他做的。起步窗口为什么必须是固定 40 秒，是他带着实测数据说清楚的。

[@meteor1101](https://github.com/meteor1101) 是拿放大镜读代码的那类人。他把整个仓库按文件过了一遍，然后一个问题一个 PR：提交台账的 pending 落得太早，本地构建失败就会永久挡住同一时间窗；登出响应里没有明确状态码被当成成功，把服务端还活着的会话留成一把 10121 的锁；退出账号时攥着全局状态锁发网络请求，整个面板跟着假死；随机钟点被要求整数的转换函数吃掉，跑出来永远是 00:00；死胡同折返那段路没算里程；派生出来的 MAC 有一半是组播地址；设备号迁移标记写盘失败不回滚，下次启动就换设备；GT4 和验证码图像里几处能直接 panic 的切片；PKCS#1 验签只比末尾十六字节，填充后面跟垃圾也照样通过。这些绝大多数是沉默的错——不崩、不报错，只是结果悄悄不对——靠读代码捞出来，比跑一遍难得多。他顺手清掉的那批过时注释里，还有一条跟代码自相矛盾了很久的步频系数。

[@windy664](https://github.com/windy664) 一直在跟几何较劲。操场外框「太圆」这个问题，最后是他改成闭合样条环、附上服务端实测才收掉；打卡点外框的长宽比下限、小场地的形状一致性，还有点位自检该标什么证据等级，也是他补的。

[@fxb666fdfds](https://github.com/fxb666fdfds) 盯的是安全和本地数据这块容易出事的地方：提交前扫描暂存凭据、控制台凭据别出现在 URL 里、并发导出不能互相覆盖、切账号只清掉该清的那份会话。

[@Goldppx](https://github.com/Goldppx) 补的是控制台日常使用里的细节：安卓端系统栏颜色跟随主题，而且主题写入改成只向控制台主页面投递的专用消息端口、校验来源和消息格式，不再让任意子帧改系统栏；账号备注可以本地保存、按备注搜索，备份导入后账号簿在同一把状态锁里同步，正在编辑的备注不会被旧簿覆盖，长备注按 Unicode 码点计数，路径段解码也不再把 `+` 当空格；地图上可以点选删除单个禁区；跑法生成支持连续抽卡自检，轮次之间留出间隔，切账号或离开页面会立刻中止，底部提示也会避开导航栏和操作条。

[@AptS-1547](https://github.com/AptS-1547) 把工程的底子垫了一遍——`ErrorKind` 类型化、厂商码统一分类、TOML 配置带环境变量覆盖层，都是那种改的时候不显眼、后面天天受益的活。他还最早把 lint 基线和类型化错误这些长期债摆到台面上。

[@freefrozen](https://github.com/freefrozen) 补了 `review` 和 `tracks --top` 两个用起来很顺手的命令，也参与了操场拟合的边界判断。[@Xia111111line](https://github.com/Xia111111line) 做了主体配速和十秒桶的平滑，以及操场打卡点的空间顺序。[@QIQI-hub-eng](https://github.com/QIQI-hub-eng) 把「本地提交开关」和「账号违规名单」这两个以前共用一个绿点、容易看串的状态分开了。[@Qziky](https://github.com/Qziky) 最早搭起 Windows / Linux 预编译包和自动发布，三端发版是从他那儿起步的。

[@XianYunYe](https://github.com/XianYunYe) 没提过代码，但 `docs/` 里相当一部分协议结论是被他逼出来的。#17 问真实客户端的硬件标识头为什么是空串、凭什么认定缺失会被标成可疑；#16 指出 `fill_derived_identity` 能生成 17 位 IMEI，跟注释里的 15 位对不上；#12 追 `segment_json` 里 `avgStep` 到底什么单位、那个 131072 状态是哪来的；#11 要必经点标记的一对一关系与半径外回退的客户端依据；#13 问 OBS 对象路径和明细格式的出处；#9 要求点位检查的结果明确标成「本地统计」，别让人误以为是服务端判定。每条都在问「依据是什么」，答不上来就只能回去重新脱壳对一遍。

[@guiawbb](https://github.com/guiawbb) 挑的是工具和配置的刺。#21 指出 config 检查漏报 `PACE_FORGE_DATA_DIR`，还把非法值显示成「生效中」；#22 说 `tools/check_secrets.py` 在非 git 目录直接抛 traceback，连带把提交钩子搞挂；#23 抓到 `export-records` 会静默覆盖同名文件、参数非法也静默回落；#24 更细——crosscheck 的重合度不含时间、日期统计写死 +8、配速能打出 `7'60"` 这种不存在的值。

[@Fmm296](https://github.com/Fmm296) 在 #37 里把「按首过次序重排点位」写成了可执行的补丁（#71），让「最近邻回退会不会毁掉首过序」从一个隐患变成确证；这条支路最后以点位钉在首次进入的弧上收掉（#122）。

依赖升级那些 PR 是 Dependabot 自动提的，省了不少盯着版本号的时间。

## 移植

有几份工作没走 PR，是核对了 fork 之后移植进主干的，这里单独说清楚。

[@r3vonutto-g](https://github.com/r3vonutto-g) 做了第五代的真机模板回放——把真机截图逐像素数字化成配速、停步和海拔模板，生成时按目标时长与里程拉伸，采样侧和仿真侧对同一条连续曲线取样。步频和步幅按 2026-12 设备重新标定（34.4/44.5 改成 65.4/37.4）、GPS 掉点换成哈希挑选、`PACE_CHECK_DUMP` 逐点导出，也都是他的。原型见 `r3vonutto-g/pace-forge` 的 `a7f25dd`、`eb91287`、`ad7c955`；移植时保留了主干的起步窗口口径，步频仍走回归标定。后来又搬了两批贴近真机的修正（`b0ae756`、`1de488b`）：海拔改回真机 600 点原曲线按时间轴回放、配速加入 55 秒槽的短期加速与怠速事件、步频目标随配速和步幅联动、路线只收闭合水面并按查询框裁剪（顺手挡住巨型障碍导致的绕远）、打卡点按首次经过选点。

[@Lvaxy-dup](https://github.com/Lvaxy-dup) 写了现在这套 React 控制台（`web/src`），常用路线预设的数据模型和迁移包的思路也来自他。原型见 `Lvaxy-dup/pace-forge` 的 `ce8eb28`（MIT）。主干保留了原有引擎、调度和 Android/CI，补齐了前端需要的后端接口，另加了定时计划页和桌面外壳；后来的账号字段、地图视野稳定性、操场切向自适应三个修复也是他提的。

[@windy664](https://github.com/windy664) 的操场跑道卫星识别也移植了进来：规划操场绕圈时先拉打卡点质心周围的高德 z18 卫星瓦片，按跑道铺装颜色（红或蓝）提取连通环带、用主轴和椭圆残差确认是整圈跑道，再按外沿尺寸量出椭圆的中心、朝向与半径；深栗色、被树荫或看台截断的跑道改从内场草地反推，纯草坪足球场会被拒掉。按点位序和空间环序两种操场绕圈都先试它，识别不到或打卡点不在椭圆上再退回原来的几何反推与样条闭环；控制台地图也顺手改成默认卫星影像。原型见 `windy664/pace-forge` 的 `0e3eeec`、`4725833`、`deaffb7`、`e72de4d`。

## 样本

提 issue 的人比写代码的人多，这很正常，因为这个项目最缺的从来不是代码。

@AptS-1547、@heimenkyou、@Zeno367、@Xia111111line、@zap068ywt-dotcom、@qingjin0132、@Bosslihaoyang、@Fmm296、@ChenYuXinALL、@2421746310、@freefrozen、@002137com、@Luvwww、@nmyjj-web、@Genius-BAN、@fA9ao、@notabear114——带 `[track]` 日志的实测反馈、逐点配速曲线截图、提交被驳回时的完整响应体，这些东西没法从静态分析里得到。很多结论是拿他们的样本反复对出来的。

@lwx1145 拿 12 分/公里的长配速样本，指出配速波动、步频步幅与海拔曲线跟真机对不上，还报了轨迹穿进足球场、多校区只有一个田径场可用；@silver-kin 一条 issue 塞了围栏整体偏移、点位要先生成轨迹才出现、登录 `-10000`、配速海拔异常四件事；@qiuqiu5562、@ywj147、@answerioor 报的都是登录和站点拉取这类「根本跑不起来」的硬故障，最早那几天就是照这些描述定位的；@27789113 提过按 IP 提交的想法，虽然没做，但这类需求也得有人开口。

## 许可

运行时依赖和许可证清单在 [THIRD-PARTY.md](../THIRD-PARTY.md)，全文在 `THIRD-PARTY-LICENSES/`。

这个仓库是**混合许可**，不是纯 MIT，根 [LICENSE](../LICENSE) 开头就写着这件事，`Cargo.toml` 的
`license` 也写成了 `MIT AND CC-BY-NC-4.0`：

`src/api/gt4.rs`、`src/api/gt4image.rs`、`src/api/cheat.rs`、`src/api/guard.rs` 四个文件衍生自
[@YanamiNeko](https://github.com/YanamiNeko) 的 NekoSportsWorldTool，版权归原作者，按 CC BY-NC 4.0
分发，**禁止商业使用**。这四个文件都做过改写（首提交时 `gt4image.rs` 与上游 99% 相同，现在最长
连续重合 20 行），改写范围与逐处重合见 THIRD-PARTY.md。因为二进制、安装器和 APK 都会把它们编进去，
所以整个发布包同受非商业条款约束。

同样是这个仓库，`src/track/biomech.rs` 的疲劳曲线和 `src/track/kinematics.rs` 的制动距离模型，
最早也是照着它的 `crates/route-planner` 起步的，后来按自己的数值口径重写过——公式形态仍相近，
所以一并记在这里。

控制台运行时依赖（React 生态、Leaflet 等，逐项清单见 [THIRD-PARTY.md](../THIRD-PARTY.md)「控制台前端运行时依赖」一节）的许可文本随 `app.js` 一起打包，`THIRD-PARTY-LICENSES/WebConsole-Runtime.txt` 是逐项核对后的版本。

与上游的代码重合不是写在文档里就完了：`tools/license_overlap.py` 能把它量出来，基线在
[tools/license_overlap_baseline.json](../tools/license_overlap_baseline.json)，口径与当前结果见
[LICENSE-OVERLAP-BASELINE.md](notes/LICENSE-OVERLAP-BASELINE.md)。

---

名字有漏的，直接开 issue 说一声，我补上。
