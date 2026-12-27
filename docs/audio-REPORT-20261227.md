# EasyDroid 音频收尾报告 — 2026-12-27

## 一句话结论

非媒体流（系统音/通知/铃声/闹钟）无声**不是 AudioPolicy 路由问题**：它们和媒体流在同一个
`AudioOut_D`（SPEAKER）线程里、音量非零未静音。无声 track 的共性是 **48000 Hz stereo 的
SoundPool 静态 track（dump 里 Type=S）**，有声的 media track 是 **44100 Hz mono 流式 track**；
这些 48k track 的 FAST(0x4) 请求被 PRIMARY(0x2) 输出拒掉（`createTrack_l(): mismatch`），
被当成普通 track 混进 44100 输出（需要 AudioFlinger 48k→44.1k 重采样）。
最可能根因：**44.1k 输出下 48k track 的 AudioFlinger 重采样/静态 track 混音路径没有出声**。
**直接验证 = 干净重启（不做 kill audioserver）的 48k policy 测试**：已备好 vendor 副本（见下）。
若 48k 下所有流都有声 → 把 policy 的 primary output `samplingRates` 改成 48000 就是最小改动。

## 当前默认（已核对，均为只读检查）

| 项 | 值 |
|---|---|
| `images-houdini-1280\kernel-ranchu` | `04F8970A…`（audio 内核，16 张 virtio-snd） |
| `images-houdini-1280\vendor.img` | sha256 `C86D15562B8C9432EAF249FE1375E2F390A5FA9BFDD5EA8D4C8BD27382B5205C`；HAL 提取 sha `8004A349…`（HAL448 低延迟版）；policy primary output `samplingRates="44100"` |
| `D:\easydroid\target\release\crosvm\crosvm.exe` | `EA64C0A3…`（crosvm-lat，win_audio `PERIOD_COUNT 4→2`） |

→ 默认已经是 audio 路线（audio 内核 + HAL448 + crosvm-lat）。`images-houdini-1280` 的
system.img/vendor.img 正在被 arm-bridge 改（*.new / *.bak-armbridge-20261227），我**没有改**
该目录任何文件。

## 根因证据（2026-12-26 的 ps2 dump，`audio-work\evidence-audio-fast\flinger-full.txt`）

- 同一 `AudioOut_D` 线程（L106）下 `8 Tracks of which 7 are active`（L208），同时含：
  - media（L210 等）：`… 44100 … 3 1 2 … FrmCnt 22448 … Latency 494.11 t`（streaming）
  - sonification（L212/215）：`S 56 … 48000 … 1 d 4 … G db -22 … L dB -6 R dB -6 … FrmCnt 4512 … FrmRdy 0 A … Latency 94.03 t`（static、48k、stereo）
  - `AudioOut_15`（TELEPHONY_TX）在另一个 output，没有这些 track。
- `dumpsys audio`：`STREAM_RING streamVolume:3 / Muted:false`、`STREAM_NOTIFICATION:3 / false`、`STREAM_ALARM:4 / false`、`STREAM_MUSIC:9`，`Devices: speaker`、`Current: 2 (speaker)`。→ 不是静音/零音量。
- `dumpsys media.audio_policy`：`Available output devices` 只有 Speaker 与 Telephony Tx；`attachedDevices` 含 Speaker；`defaultOutputDevice=Speaker`。所有 stream 都能走到 Speaker → 不是 stream-type 路由缺失。
- `/vendor/etc/primary_audio_policy_configuration.xml`：只有一个 `primary output` mixPort，
  `flags="AUDIO_OUTPUT_FLAG_PRIMARY"`，`samplingRates="44100"`；无 fast/deep_buffer/offload mixPort；
  `No FastMixer`。→ 48k track 一定被 44.1k 输出重采样。
- logcat：`AudioFlinger: createTrack_l(): mismatch between requested flags (00000004) and output flags (00000002)`（正是这些 sonification track 创建时）；之后无其它 audio 错误；`pcm_write failed = 0`；`pcm_open failed = 0`。
- 12-26 的 48k live 实验（bind-mount 改 policy + `killall audioserver`）：`AudioOut_D` 变 `48000 Hz / HAL frame count 1056`，volume 键与 Ringtone 都产生 track，**但之后没有新的 `win_audio … Rendering` 日志**（之前 44.1k 有）。**该实验被 kill audioserver 混淆，不能当结论**；且当时立即回滚了。
- 其它事实：`/system/media/audio` 不存在，但 `/product/media/audio/{ringtones,notifications,alarms,ui}` 齐全，setting URI 可解析到 `/product/media/audio/notifications/pixiedust.ogg`（文件不缺）。

## 已落实的私有改动（未动共享镜像）

1. **`D:\crosvm-exp\audio-work\vendor-houdini-1280-audio48k.img`**
   - 来源：当前默认 `images-houdini-1280\vendor.img`（C86D1556…）的**副本**，只改
     `/etc/primary_audio_policy_configuration.xml` 的 primary output 行：
     `samplingRates="44100"` → `"48000"`（input 仍 44100）。
   - 回读 XML 校验 OK；`e2fsck -fn` clean；生成脚本
     `D:\crosvm-exp\audio-work\apply-policy48k-houdini.sh`（脚本尾部有 CRLF 报错但主体已成功）。
   - **sha256 `fe1be74f0c8dba591e4c25b833fef0720fe28af17ebc22da71038fbcf4b7ad2e`**
     （源 vendor C86D1556，HAL 仍是 8004A349）。
2. 之前已有的 48k 变体：`D:\crosvm-exp\lead4\images-audiolat48k\vendor.img`
   sha `4569EB09…`（基于 final vendor 98F2AE6E）。**建议优先用新的 fe1be74f**（基于当前默认）。
3. 48k 测试用 harness（已存在）：`lead4\boot-final48k-w.ps1`（$ImgDir=lead4\images-audiolat48k，
   crosvm-lat，v3 6GiB 模板，cmdline `androidboot.logcat=*:w`）。
   若要测 fe1be74f：把它放到某个私有 images 目录的 vendor.img，用同款 harness 把 $ImgDir 指过去即可
   （其余 system/product/system_ext/kernel 可用硬链接）。**这些都要 lead 在单槽位里跑，我没有跑 VM。**

## 建议的最小测试步骤（lead 执行）

1. 用 `vendor-houdini-1280-audio48k.img` 替换某个**私有 images 目录**的 vendor.img（不要原地改
   images-houdini-1280；如需写回共享镜像，先 `Copy-Item vendor.img vendor.img.bak-lead-audio`）。
2. 启动后 `su 0 dumpsys media.audio_flinger | grep -E "Output thread|Sample rate|HAL frame count"`：
   期望 `AudioOut_D: Sample rate: 48000 Hz`，`HAL frame count: 1056`（44.1k 时为 448）。
3. 触发：`su 0 input keyevent 24`（音量/系统音）、设置里听铃声、`su 0 cmd notification post` 或
   用户点按；**看用户是否听到非媒体流声音**。
4. 若 48k 下非媒体流有声 → 把 `/vendor/etc/primary_audio_policy_configuration.xml` 的 primary
   output `samplingRates` 改为 48000（就是上面 1 行的 diff）写回正式 vendor，保留；
   如果 44.1k 媒体反而变哑，则考虑改成 `samplingRates="48000,44100"` 或加 FAST mixPort（待定）。
5. 若 48k 下仍无声 → 说明不是采样率，下一步查：static(SoundPool) 48k track 的混音/重采样
   （可把 48k 测试的 flinger dump 发我），或加 `AUDIO_OUTPUT_FLAG_FAST` 的 mixPort 试验。

## 顺带（延迟/稳定性）

- 延迟：默认已是 HAL448（`kOutBufferDurationMs 22→10`、talsa `period_count 8→2` → ALSA buffer
  177→20ms）+ crosvm-lat（win_audio `PERIOD_COUNT 4→2`）。ps2 dump 的 AudioTrack `Latency 494.11ms`、
  `FrmCnt 22448=23×976`（旧 afFrameCount）；新 HAL 448 按 `calculateMinFrameCount` 应给 896 frames。
  新数值没有量到（adb 造不出持续 AudioFlinger track，poll 无命中）。48k 测试也会改变这个值。
- 卡顿：top 显示 rild 79%、**logd 59%**（`androidboot.logcat=*:i` 全量写 serial）、SF 19%、
  audioserver 0.4% → 不是音频线程；建议 harness cmdline 改 `androidboot.logcat=*:w`
  （`boot-final48k-w.ps1` 已改）。
- 稳定性：audio 内核下 crosvm main 崩过 3 次（518.8s 0xC0000374；213.4s 0xC0000005 one-global；
  2694.4s 0xC0000005），baseline 内核从未崩；无 stack。当前默认 crosvm 就是 audio 路线
  （EA64C0A3），风险仍在。可考虑下次崩时开 WER LocalDumps 抓 dump。

## 没有改的东西

- 没有改 `images-mini160`、`images-houdini-1280` 的任何文件；没有改 `D:\easydroid` 源码/配置；
  没有 git commit；没有自己跑 VM；没有 kill 任何 crosvm。
- 笔记本外新产物：`audio-work\vendor-houdini-1280-audio48k.img`、`apply-policy48k-houdini.sh`、
  本报告。
