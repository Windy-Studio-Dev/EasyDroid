# EasyDroid crosvm 稳定性排查（2026-12-27）

> 范围：`run-4796-1798347506874-0`（13:01:03 退出）以及今日/昨夜其它 crosvm 早退 run。
> 产出人：crosvm-stability（子智能体）。不改 `apps/desktop/**`、`crates/easydroid-core/**`。
> 改了两处：`D:\gfxstream-upstream`（见 §4，带备份）和本文档。未做 git commit。

## 0. 一句话结论

**crosvm 主进程（`ProcessType::Main`，crosvm.exe）在 host gfxstream 的 GL 路径里原生崩溃
（`0xC0000374 STATUS_HEAP_CORRUPTION`，13:01 那次有 WER + dump 证实），不是 Rust panic、不是
gfxstream/slirp/block/net 子进程先出错、也不是宿主 EasyDroid 调 stop。**
F1 的 `Unhandled scancode`、serial 536 刷屏和 broker 的 Forcibly closing 都是无关/善后现象。
今天连续的 0xe0800374 是同一类死法。**根因不是短期能修死的单点 bug**：昨夜到今晨的 4 份 dump
落在 gfxstream host GL/Vulkan 的 4 个不同位置，是 host gfxstream 层的系统性原生内存问题。

本轮已经落了一个可测试的 gfxstream 补丁（给未加锁的 TransferRead/TransferWrite 路径补
`hostGlCommandMutex`，重编并部署 DLL）并跑了 60s soak 验证 —— 结果见 §4.4。

---

## 1. 13:01:03 这次：证据链

### 1.1 Windows 事件日志 / WER / dump（决定性证据）

`Get-WinEvent Application`：

```
2026-12-27 13:00:56  Application Error  1000
  出错应用程序名称：crosvm.exe，版本 0.0.0.0
  出错模块名称：ntdll.dll，版本 10.0.26100.10248
  异常代码：0xc0000374        错误偏移：0x0000000000112f75
  出错进程 ID：0x8E4 (=2276)   出错应用程序开始时间：0x1DD95BEE8B3EB6B
  Faulting 应用程序路径：D:\easydroid\target\release\crosvm\crosvm.exe

2026-12-27 13:01:02  Windows Error Reporting 1001 (APPCRASH)
  故障存储段 1592986513973845847, 类型 4
  P4 StackHash_56b9  P7 c0000374  P8 PCH_18_FROM_ntdll+0x166F44
  Report ID b94b0121-a821-4e69-909d-771dfb7c0ecd
```

- WER `Report.wer` 的 `EventTime=134428212570746353` → **13:00:57.074**；进程 start time
  `0x1DD95BEE8B3EB6B` → **12:58:27.141**（与 run 目录名 / start-trace 一致）。
- dump：`C:\Users\Xiaofei\AppData\Local\CrashDumps\crosvm.exe.2276.dmp`（44,927,935 B）。
  文件创建 13:01:02.938，写完 13:01:03.300。
- 13:16 / 13:20 两次没有新的 Application Error/WER/dump（WER 对同一 app 短时间多次崩溃会被
  限流；13:16 那次没有 — 所以它没有栈可读，只有 broker 码）。**13:01 这次是唯一有 dump 的 0374。**

> 注意：13:01 的 WER 异常时间是 13:00:57，早于 `main_syslog` 最后两条 F1 scancode（13:01:03.311）。
> WER 写 45MB dump 期间进程的其它线程仍在跑（所以 13:01:03 还有新日志），dump 写完进程才终止
> （main_syslog 最后一行 13:01:03.315，dump 写完 13:01:03.300）。**F1 是崩溃已发生后
> 漏进来的噪音，不是原因。**

### 1.2 broker 码 0xe0800374 怎么解

`crosvm_cli/src/sys/windows/exit.rs::to_process_type_error()`：`0xC0000374 | VENDOR(0x20000000) |
command-type(Main=2)<<22 = 0xE0800374`。命令类型 bits (`>>22 & 0x1f`) = **2 = ProcessType::Main**。
broker 的 `first_nonzero_exitcode` 来自 **Main 自己**（`broker.rs:1054-1078`），
`main exited, but a child exited with an error.` 是 `Token::MainExitTimeout` 时报的
（`broker.rs:1103-1108`）。

| broker 码 | 原始 NTSTATUS | 含义 |
|---|---|---|
| `0xe0800374` | `0xC0000374` | STATUS_HEAP_CORRUPTION（今日 ×5：smoke 4 + run 1） |
| `0xe0800005` | `0xC0000005` | STATUS_ACCESS_VIOLATION |
| `0xe0800409` | `0xC0000409` | fail-fast（`FAST_FAIL_FATAL_APP_EXIT`，subcode 7 → abort） |

（`0xe07f0097` 是更老的 12/20 一次 `UnknownError`，配置已不同，不参与本次判断。）

### 1.3 2276.dmp：崩的是哪个线程、哪条栈

用 `minidump` 解析 exception stream（exception thread 15744 = 0x3D80，code 0xC0000374，
ExceptionAddress = ntdll+0x112f75，ExceptionInformation[0]=0x7ff94b7020e0），再用
`dbghelp` 加载 `D:\gfxstream-upstream\build\gfxstream_backend.pdb`（DLL 时间戳 `0x6b2f5198` 与
dump 里 gfxstream_backend.dll 的完全一致）做行号级符号化：

- 线程 15744 在 main_stderr 第 17585 行有明确身份：
  `[gfxstream] RenderThread 000000007E76CA50 tid=15744: GL decoders initialised (contextId=12 name=RenderThread ...)`。
- 栈（内 → 外，节选；行号来自 PDB 行表）：

```
ntdll.dll+0x112f75                       RtlReportFatalFailure (0xC0000374)
libGLESv2.dll / nvoglv64.dll             ANGLE(Vulkan backend) → NVIDIA 驱动 的一串帧
gfxstream_backend.dll+0x3a4568  host\gl\glestranslator\egl\egl_imp.cpp:1138-1139
                                         EglImp::eglMakeCurrent 的 releaseContext 分支: flush()
gfxstream_backend.dll+0x5ca228
gfxstream_backend.dll+0x76127   host\read_buffer.cpp:139
gfxstream_backend.dll+0x148e4b  host\gl\emulation_gl.cpp (releaseSelectedContext)
gfxstream_backend.dll+0x14949d  host\gl\emulation_gl.cpp:1505-1506
                                         eglMakeCurrent(NO_SURFACE,NO_CONTEXT); tlSelectedContextActive=false
gfxstream_backend.dll+0x1d017   host\render_thread.cpp:943-946
                                         decode batch 末尾 FrameBuffer::getFB()->releaseGlContext()
gfxstream_backend.dll ...
gfxstream_backend.dll+0x67be0   common\base\Thread_win32.cpp:123   (线程入口)
```

（`SymFromAddr` 的函数名没取到，只有 PDB 行号，函数名用行号对照源码确认。）

对应 EasyDroid 对 gfxstream 的改动：`render_thread.cpp` 每处理完一批 GL 命令：
`activateGlContext()` → decode → `releaseGlContext()` → `eglMakeCurrent(0,0,0)` →
gfxstream EGL 层对旧 context 调 `flush()`（glFlush）→ ANGLE → NVIDIA。**`main_stderr` 里
`activateSelectedContext ... wasActive=0` 反复出现（1256–1561 行段一连 12 条 same tid 1780）
证明确实是每批 release 再 activate。**

`gl_command_mutex.h` 的注释自己写着「gfxstream GL translation layer 与 ANGLE 不能并发进入」，
但 `hostGlCommandMutex` 全树只有 3 个文件在用（`render_thread.cpp`、`post_worker_gl.cpp`、
定义处），见 §4.1。

### 1.4 不是谁：逐项排除

- **不是 panic/abort**：main_syslog / main_stderr 在崩前没有任何 `panicked` / `exiting with error`
  （main() 的 Err 分支才会打 `exiting with error` 并返回 Exit 枚举的 `0xE00000xx`；成功退出是
  `CommandStatus`，也不是 0xC0000374。日志里没有任何 `exiting with error`）。Rust panic 是 101
  或 0xC0000409。
- **不是子进程先出错**：`0xe0800374` 的 command-type bits=Main（§1.2）；`slirp_syslog.log` 的
  `BrokenPipe`（13:16:15）与 broker 的 `Forcibly closing (Slirp/Block/Net/Metrics)`（13:01:06.917 起）
  都在 main 的日志停止（13:01:03.315 / 13:16:11.406）**之后**，是 broker 对 main 死亡的清理；
  各 child 的 `exit code: 1` 是被 kill 的结果，不是起因。
- **不是宿主 stop**：宿主 stop 会整个进程树被终止，broker 不会有机会打出
  `main exited, but a child exited with an error` 的 `0xe0800374`。13748 run 的 `0xe0800005`
  同理解码为 Main 0xC0000005（access violation）。
- **不是 F1**：见 §1.1 时间线；且崩的栈在 gfxstream RenderThread，和窗口消息线程/键盘无关；
  13:16、13:20、12:06、09:59 的 0374 run **没有** `Unhandled scancode` 日志也照样崩。
  `gpu_display\src\gpu_display_win\keyboard_input_manager.rs:101` 只是 `error!`（不 panic、不 abort），
  F1 的 scancode 只是没被 `KeycodeTranslator::translate` 识别。
- **不是 serial 536 风暴**：`arch::serial::sys::windows serial input read failed ... (os error 536)`
  从开机第 1 行一直刷到死前（约 40–50 条/秒），所有 run 都有（包括不崩的）；只是 WARN 级
  忙等日志（见 §3），不致命。
- **不是 `main_stderr` 的 gfxstream ASG 日志量**：20MB 只是 verbose 日志；最后几行永远是
  `createFence` / `fence completion callback`。

### 1.5 时间线（13:01 run，主机本地时间 / UTC+8）

| 时刻 | 事件 |
|---|---|
| 12:58:27.141 | crosvm main 进程创建（start-trace `spawned pid 2148` → main pid 2276） |
| 12:58:27.575 → | main_syslog 开始；serial 536 开始刷 |
| 13:00:56 | Application Error 1000 写入（PID 2276，0xC0000374，ntdll+0x112f75） |
| 13:00:57.074 | WER EventTime |
| 13:00:56 | main_stderr 最后一次写入（gfxstream 日志线程在此停了/写不进去了） |
| 13:01:02.938 / 13:01:03.300 | dump 开始写 / 写完 |
| 13:01:03.311 / .315 | 两条 `Unhandled scancode`（F1）——进程虽已判死但其它线程还活着 |
| 13:01:03.315 | main_syslog 最后一行；main 不再写任何日志 |
| 13:01:06.917 → 13:01:10.4 | broker: Forcibly closing Slirp/Block×5/Net/Metrics → `0xe0800374` → exit |

### 1.6 今天全部“早退”run（broker 码非空）

| instance | 启动 | 最后 main 日志 | 活多久 | broker 码 | 解码 |
|---|---|---|---|---|---|
| smoke-1798336611672 | 09:56:51 | 09:59:04 | 133 s | 0xe0800374 | Main HEAP_CORRUPTION（推断，无 dump） |
| smoke-1798338478988 | 10:28:08 | 10:30:54 | 166 s | 0xe0800005 | Main ACCESS_VIOLATION |
| smoke-1798341852382 | 11:24:13 | 11:25:56 | 103 s | 0xe0800005 | Main ACCESS_VIOLATION |
| smoke-1798344240190 | 12:04:00 | 12:06:20 | 140 s | 0xe0800374 | Main HEAP_CORRUPTION（推断） |
| run-13748-1798344800945 | 12:13:21 | 12:15:16 | 115 s | 0xe0800005 | Main ACCESS_VIOLATION |
| run-4796-1798347506874 | 12:58:27 | 13:01:03 | 156 s | 0xe0800374 | **Main 0xC0000374，有 WER + dump 2276** |
| smoke-1798348409231 | 13:13:29 | 13:16:11 | 162 s | 0xe0800374 | 同上（无 dump）；guest dnsok 13:16:14 → 崩前 ~15s |
| smoke-1798348671725 | 13:17:52 | 13:20:37 | 165 s | 0xe0800374 | 同上（无 dump）；guest dnsok 13:20:41 → 崩前 ~15s |

昨夜/凌晨还有：run-26548 23:47:27 `0xe0800005`（dump 8428）、run-22968 00:20:52 `0xe0800409`
（dump 17848）、run-15448 00:43:35 `0xe0800005`（dump 28136）。

（`[broker empty]` 的 run 是 smoke 结束后宿主正常清理，不算崩溃。）

**观察**：4 次 0xe0800374 分别活 133/140/156/162 秒，均在 `dnsok=1` 之后约 4–20 秒，都是刚进
launcher / 正在 `am start settings`、`input keyevent BACK` 的活跃期。但 0xe0800005 的 run 有的
在 103–166 s 也在同一时期 → 触发窗口就是「开机刚完成、SurfaceFlinger/RenderThread 最忙」的阶段。
两次 smoke 崩溃时 guest 时钟比主机快 ~18 s（最后一条 guest logcat 时间 − 主机 main_syslog 最后
写入时间），算 dnsok 时要减掉。

---

## 2. 历史 dump 的栈（同版 gfxstream DLL：timestamp 0x6b2f5198 / 0x62a000 字节）

用同一份 `gfxstream_backend.pdb` 行号符号化（4 份 dump 的 gfxstream DLL size/timestamp 完全相同，
libGLESv2 也相同）：

| dump | 崩溃 | 线程 | 栈顶（内 → 外） | 判断 |
|---|---|---|---|---|
| crosvm.exe.2276.dmp (13:01:03) | 0xC0000374 | 15744 gfxstream RenderThread ctx=12 | egl_imp.cpp:1138 flush → ANGLE → ntdll | §1.3：每批 release context 的 flush |
| crosvm.exe.28136.dmp (00:43:35) | 0xC0000005 | 8936 gfxstream post worker | share_group.cpp:197 ← gles_v2_imp.cpp:671 (glBindFramebuffer) ← gles_context.cpp:1579 ← **display_gl.cpp:193**（blit 分支 glBlitFramebuffer 之后）← post_worker_gl.cpp:238 ← frame_buffer | `EASYDROID_POST_MODE=blit` 的 post 路径仍会 AV |
| crosvm.exe.8428.dmp (23:47:27) | 0xC0000005 | 25332 **virtio-gpu 前端线程** | gles_v2_imp.cpp:4000/4051 glReadPixels ← egl_imp.cpp:268 ← **color_buffer_gl.cpp:579** ← color_buffer.cpp:341 ← frame_buffer.cpp:5343 ← virtio_gpu_resource.cpp:930 (ReadFromColorBufferToLinear) ← virtio_gpu_resource.cpp:729 (TransferRead) ← virtio_gpu_frontend.cpp:621 (transferReadIov) ← virtio_gpu_gfxstream_renderer.cpp:409 | 在 TransferRead 里调 glReadPixels；**这条路径没拿 hostGlCommandMutex** |
| crosvm.exe.17848.dmp (00:20:59) | 0xC0000409 (subcode 7 = abort) | 15964 | logging.cpp:125 (FATAL) ← vk_common_operations.cpp:3726/3745 ← color_buffer_vk.cpp:138 ← color_buffer.cpp:622 ← frame_buffer.cpp:2491 ← virtio_gpu_resource.cpp:443 ← virtio_gpu_frontend.cpp:569 ← ... | 当时 guest Vulkan 开着；host Vulkan 路径 FATAL→abort（早期配置） |

→ 不是一条栈。**gfxstream host 的 GL present / glReadPixels / context release flush 都要炸，
都是同一 DLL。** `EASYDROID_POST_MODE=blit` 解决的是 `TextureDraw::drawImpl` 那条，但 ANGLE
在这个 gfxstream 下的并发/状态问题还在别处冒出来。

---

## 3. 那 4 次「开机中途自己退出」与 serial 536 是什么

- 上面表中 10:28、11:24、12:13、12:04 等 run 就是之前说的早退；**全是 Main 的 NTSTATUS 原生崩溃**
  （0xC0000005 / 0xC0000374），不是“无 Windows 崩溃事件所以不明”。今天早上之所以没看到 WER 事件，
  是因为 WER 只在部分崩溃上生成了 1000/1001/dump（限流），broker 码才是稳定证据。
- **serial 536**：`arch/serial/sys/windows` 的读取循环在 `ERROR_PIPE_LISTENING`（536）时直接
  `warn!` 然后立刻再读 → 每 ~20 ms 一条的忙等日志。所有 run（含不崩的）全程都有；只浪费 CPU/磁盘
  （main_syslog 1.4MB，其中绝大部分是它），不是崩因。可单独做个退避（§5.3）。
- `slirp_stdout.log` 的 “No IPv6 DNS servers found” 是 slirp 正常输出；`slirp_syslog.log` 的
  BrokenPipe 是 main 死后的事情。

---

## 4. 本轮落地：gfxstream host GL 加锁（已改、已编、已部署、已跑 2 轮 → 见 4.4）

### 4.1 假设

`hostGlCommandMutex`（`host/gl_command_mutex.h`，recursive_mutex，EasyDroid 自己加的）的注释说
「gfxstream GL translation layer 和 ANGLE 不能并发进入」。但现在只有
`render_thread.cpp`（decode 每一批）和 `post_worker_gl.cpp`（post/clear/compose）持有它；
`virtio_gpu_frontend.cpp` 的 `transferReadIov` / `transferWriteIov` 会经 `VirtioGpuResource::
TransferRead/Write` → `FrameBuffer::readColorBuffer/updateColorBuffer` → `ColorBufferGl::
readPixels/upload` → **glReadPixels / glTexSubImage2D**，没加锁。8428 dump 正好死在这条路径
（前端线程、mutex 外）。这解释了「RenderThread 的 flush 里报 heap corruption（检测点）而
真正的写坏来自并发 GL」的时序。

### 4.2 改动（`D:\gfxstream-upstream`，未 commit）

`git diff` 见 `D:\easydroid\docs\stability-20261227-gfxstream-mutex.patch`（同样的内容）。

```
host/virtio_gpu_frontend.cpp:
+ #include "gl_command_mutex.h"
  VirtioGpuFrontend::transferReadIov(...) {  + std::lock_guard<std::recursive_mutex> hostGlLock(hostGlCommandMutex());
  VirtioGpuFrontend::transferWriteIov(...) { + std::lock_guard<std::recursive_mutex> hostGlLock(hostGlCommandMutex());
```
（recursive_mutex，decode 路径已持锁时重入也安全；没有改 RenderThread / post 的既有锁。）

### 4.3 构建 / 部署

- `D:\gfxstream-upstream\build.cmd`（vcvars64 + cmake --build build -j8），增量 **49 s**，exit 0。
- 新 `gfxstream_backend.dll`：6,429,184 B，sha256
  `AF3269100DEE53EB42988B832CF233F2711CD01CB2E2ACB4EC06A64B8A8C5BF7`；
  旧 DLL 是 `E19A512A…`（6428672 B）。
- 部署（都先备份 `*.bak-before-mutexfix`）：
  - `D:\easydroid\target\release\crosvm\gfxstream_backend.dll`（实际加载：`crosvm_binary()` 返回 exe 同级的
    `crosvm\crosvm.exe`，`program_dir=D:\easydroid\target\release\crosvm` 在 PATH 最前）
  - `D:\easydroid\artifacts\android12-crosvm-2026-12-19\gfxstream_backend.dll`
  - `D:\easydroid\bin\crosvm\gfxstream_backend.dll`
  - `D:\easydroid\target\debug\crosvm\gfxstream_backend.dll`
- 回滚：把对应 `*.bak-before-mutexfix` 拷回即可。

### 4.4 验证

**第 1 轮：PASS（18/18）**　`easydroid-smoke.exe --timeout 420 --soak 60`，13:31:33 启动，
实例 `smoke-1798349493726`。booted in 148 s；之后 60 s soak 全程 alive；`settings_roundtrip
open=true back=true`、`home_key` 都过（之前几次 0x0374 正是死在这一步）；`crosvm_alive —
crosvm pid 19268 running=true`；`soak_no_new_crashes` crash 0→0、tombstones 36→36。
日志 `D:\crosvm-exp\smoke-mutexfix-1331.log`，JSON `smoke-mutexfix-1331.json`。
对比：同一 smoke 流程 09:56 / 12:04 / 13:13 / 13:17 四次全在 boot 后 ~15 s（settings 阶段）
以 0xe0800374 死。**一轮 PASS 只是强信号，不是 100% 证明**（崩的概率本来就不是 100%）。

**第 2 轮（带 APK）**：`--apk D:\Download\gsz1_913230.apk --package com.zeptolab.ctr.ads --soak 60`，
13:35:53 启动（实例 `smoke-1798349753295`）。booted in 139 s；`settings_roundtrip`、`home_key`
PASS；**`crosvm_alive` PID 15860 PASS；`soak_alive` PASS**；APK 安装成功。`18/21 passed`，
3 个 FAIL 都是 **guest 侧**：`apk_launch` 时当前窗口是 `Application Error: app.lawnchair`
（Lawnchair 的已知崩溃弹窗，见 HANDOFF 11:30）、`crash_buffer 0→3`、`tombstones 36→38`
—— **host crosvm 没崩、没掉 device**。日志 `smoke-mutexfix-1338-gsz.log`。
→ 两轮合计：**host 存活 2/2**（其中 1 轮 18/18，1 轮 18/21 但 host 相关项全过）。
基线（今天 09:56–13:20 的 smoke）：崩 6 次（4×0xe0800374 + 2×0xe0800005），之后两轮干净。
不是 100% 的基线，因此仍属「强信号」而非证明；见 §4.5。

---

### 4.5 样本量 / 怎么读这个验证

今天（12-27）用本镜像跑的 `smoke-*` 实例按 broker 日志分类：**崩 6 次**
（09:56、10:27、11:24、12:04、13:13、13:17；4×0xe0800374 + 2×0xe0800005），**干净 15 次**，
另有 4 次没有 broker 日志、1 次其他。基线崩率 ≈ 6/21 ≈ 29 %。
→ 加锁后前两轮干净；但按基线「两轮都干净」的概率仍有 ≈ 0.71² ≈ 50 %，**两轮只是中等强度信号**，
所以继续跑（见 §4.6 的追加轮次）。另一方面，这个改动只针对「未加锁的 TransferRead/Write 并发 GL」
这一条机制；即使它有效，别的崩溃点（post blit、其它未加锁的 GL 入口）仍可能以低概率出现。

### 4.6 追加轮次

- 13:40:49 尝试第 3 轮（无 APK，`--soak 60`）→ smoke 立刻退出（exit 2）：
  `10 crosvm.exe process(es) already running — close EasyDroid first` +
  `userdata.img 不是可识别的 ext4 userdata 镜像`。原因是 13:40:08 有 `easydroid-desktop.exe`
  （PID 17008）被启动、13:40:23 起了 `run-17008-1798350023566-0` 并占用着 userdata.img
  （**不是本次排查起的**）。未干扰该 VM；第 3 轮无结果。
- 13:41 后的 VM 状态：`easydroid-desktop`/crosvm 在跑，本 agent 不再动 VM。观测（只读）：
  该 `run-17008-1798350023566-0` 13:40:23 起，到 13:44:28 仍存活（>4 分钟，已过基线的开机后
  ~15–20 s 崩溃窗口，`main_syslog` 持续在写、broker 为空）。若它确实加载了新 `gfxstream_backend.dll`
  （4 个副本都已换），这是第 3 个非本 agent 控制的存活样本（不计入 2/2 的正式验证）。
- **最终验证结论（14:00 前）**：mutex 补丁后 **host 存活 2/2 轮**（1 轮 18/18，1 轮 18/21 但 host
  相关项全过、3 个 FAIL 全是 guest app 崩溃）；基线约 29% 崩。信号正向但不具统计决定性，
  建议合并后继续多轮观察；若再遇 0xe0800374，回滚 `*.bak-before-mutexfix` 并试 §5.2 的
  egl_imp flush 单点。

## 5. 还可以做什么（按可行性）

1. **验证结论**：两轮 host 存活（1×18/18；1×18/21 但 host 项全过），保留该补丁，合并后继续多轮观察
   （样本量见 §4.5）。若再次 0xe0800374：回滚 `*.bak-before-mutexfix`，改试 §5.2 的 egl_imp flush 单点。
2. **最可能直接绕开 2276 的 flush 死法**：gfxstream `host/gl/glestranslator/egl/egl_imp.cpp`
   1136-1139，releaseContext 分支里对旧 context 调 `flush()`（glFlush）。可以只在
   `releaseContext` 分支不调这个 flush（ANGLE 的 eglMakeCurrent(NULL) 自己也会 flush 资源）。
   一行删除 + 增量编译 50 s。**未验证，仅在 §4.4 失败后试。**
3. **如果 0x0374 仍在**：试另一条 bypass（EasyDroid 侧，需 lead 改 `emulator.rs`）：
   - `EASYDROID_CROSVM_SOFTWARE_RENDER=1` 环境变量（`build_crosvm_launch_spec` 会走
     `ANGLE_DEFAULT_PLATFORM=swiftshader` + SDK PATH，完全绕开 NVIDIA/ANGLE-Vulkan；慢但可用来
     验证“是否 host GPU 路径”）。
   - `wsi=vk`（`--gpu ...,wsi=vk`，host 走 CompositorVk/DisplayVk 原生 swapchain，不经过
     DisplayGl；**需要同时把 guest Vulkan 打开**，目前 emulator.rs 把 guest_vulkan 和 wsi 绑在
     `RendererKind::Vulkan`。12/26 W 组 host 3/3 没崩但 guest RenderThread 崩 1/3）。
   - 不建议再由用户在窗口上敲 F1 之类的“验证”，它们已证实与此无关。
4. **剩下的结构性建议**（这条线 14:30 前来不及）：
   - 把 `hostGlCommandMutex` 扩到**所有** host GL 入口（不止 TransferRead/Write：virtio-gpu 前端的
     resource create/destroy、blob map、readBuffer/updateBuffer、snapshot 等，凡是会进 `FrameBuffer`
     的 GL 调用）。
   - `EmulationGl::releaseSelectedContext` 的每批 `eglMakeCurrent(NULL)` 是否必需？它是「同一
     context 不能被两个线程同时 current」的妥协；可改成「在别的线程要 activate 同一个
     context 之前才 release」，减少 flush 次数。
   - 把 `arch/serial/sys/windows` 的 536 改成退避 sleep（非崩因，纯降噪）。
5. **诊断增量**：在 WER 限流时 0x0374 的 dump 会丢；可在 crosvm Windows 侧自己装
   `SetUnhandledExceptionFilter` 或用 `MiniDumpWriteDump` 写一份到 logs 目录（本次没做）。

---

## 6. 复核命令

```powershell
# WER / 异常
Get-WinEvent -FilterHashtable @{LogName='Application'; Id=1000; StartTime=(Get-Date '2026-12-27 12:59')} | ? Message -match crosvm
# broker 码
Select-String D:\EasyDroidData\instances\run-4796-1798347506874-0\crosvm-logs\broker_syslog.log -Pattern 'Broker encountered'
# dump 解析脚本（本轮写的，可复用）
python D:\crosvm-exp\stability-20261227\_stack_exports.py C:\Users\Xiaofei\AppData\Local\CrashDumps\crosvm.exe.2276.dmp
```

附：本轮临时解析脚本一开始写在 `docs\_*.py`，已挪到 `D:\crosvm-exp\stability-20261227\`
（`_stack_exports.py`、`_sym.py`、`_gaddr.py`、`_getbase.py` 等），仅供复现。
