---
name: Bug 反馈
about: 运行结果不对、App 端显示或判定异常
labels: bug
---

**版本**：release 的 vX.X.X / main 的 commit 短号

**跑法**：CLI 命令原样 / 网页选项截图，里程 ___ 配速 ___（记分跑还是自由跑）

**终端日志**：`[track]` `[points]` `[obs]` 开头的行全部贴上（没有日志的反馈很难查）

**App 侧现象**：轨迹图 / 配速图 / 步频图截图（有对照的真机记录更好）

**学校配置**：打卡点几个、有没有围栏、操场是标准 400m 还是小场（不知道就填「不清楚」）

**记录 rrid**：被标记录或异常记录的 rrid（如有）

**服务端判定回读**：`pace-forge review 10` 与 `pace-forge record <rrid>` 的输出（重点：`status`、`isCheat`、`unCompleteReason`、`reasonList`）

**违规名单自查**：`pace-forge cheat` 的退出码（0 无记录 / 2 已标记 / 3 结果未知或过期）

**时间差**：提交时间 ___，发现被标或异常的时间 ___

**App 原文**：界面显示的是「运行环境数据异常」「运动数据有问题」还是其他文字
