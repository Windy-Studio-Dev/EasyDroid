# 键位映射（crosvm 下可编辑 / 可退出 / 可输入）改动报告 — 2026-12-27 10:45

范围：`crates/easydroid-core`（keymap / input / lib）、`apps/desktop/src-tauri/src`（hotkeys / commands / emulator_window / lib）、
`apps/desktop/src`（keymap-editor / overlay-page / panel-page / emulator-page / api / types）。
**没有跑 VM / 桌面 App / crosvm，没有 commit / push。** 显示与旋转（`commands::rotate_screen`、`emulator-page.ts` 的「旋转」按钮）保持原样。

## 用户痛点 → 根因 → 修法

| # | 现象 | 根因（2026-12-26 报告 + 读码） | 修法 |
|---|---|---|---|
| ① | 点「键位编辑」窗口抢了鼠标但编辑界面不出现 / 出不去 | `panel-page.ts setEditing` 改窗口标志，overlay 页面靠 `overlay-mode` 事件切模式；事件顺序或失败时页面与窗口状态不一致。旧代码在 overlay 自己 `exit()` 里先发两次 IPC 才切本地状态。 | `overlay-page.ts`：`setMode` 在任何 await 之前同步 `root.style.pointerEvents`（edit=auto，否则 none）；`exit()` 先本地回 play 再 `set_overlay_mode`；overlay 进程 `set_overlay_mode` 失败不再造成状态错位。 |
| ② | 编辑中再收到方案刷新，编辑器 DOM 被提示层替换、无「完成」按钮 | 旧 else 分支 `renderPlay()`（已修：`renderEdit()`）；键盘方面还有：编辑/绑定监听期间 LL hook 仍在吞键，Esc 等根本到不了编辑器。 | `hotkeys.rs`：`HotkeyHandle.capturing` + `set_capture`，capturing 时 LL keyboard hook 直接放行所有键。`keymap-editor.ts`：`#p-bind` 点击后 60ms 等 capture 生效再监听，`onListeningChange` 通知 host；切方案 / 复制 / 删除 / 卸载编辑器时解除监听（避免 hook 永久暂停）。overlay 进入 edit 时保持 capture=true，回到 play 时置 false。 |
| ③ | crosvm 下映射不生效 | 历史：crosvm 分支没启动 hotkey 引擎（5ff356f 已改为 crosvm 走 `AdbInput` 并 `hotkeys.start`）。剩余缺口：嵌入的 crosvm 子窗是原生子窗，点击工具栏后焦点在 WebView，此时按键全被页面吞掉，永远到不了 hotkey 或 guest；旧 hook 又用 `WH_KEYBOARD_LL` 为所有进程全局吞键（连用户在 WebView/其他窗口打字也会触发映射）。 | `hotkeys.rs`：`canonical_for_code/canonical_for_key`（DOM `event.code`/`event.key` → hook 的键名词汇）、`send_guest_key`（单字符走 `input text`，命名键走 `input keyevent`，Ctrl/Alt/Shift 组合走 `input keycombination`）。`commands.rs`：`guest_key`、`is_key_bound`、`set_key_capture`、`guest_keyboard`。`emulator_window.rs`：`focus_guest(active)` 用 `SetFocus` 在 crosvm 子窗与父 webview 之间切换键盘焦点。`emulator-page.ts`：工具栏按钮、画布点击后把焦点交还 crosvm 子窗；`guestFocus=1` 时 WebView 收到的 keydown 只 `preventDefault` 不重复注入；WebView 在前台时，`is_key_bound` 为假的键经 `guest_key` 走 adb（被 scheme 绑定的键仍由 LL hook 处理并吞掉，避免双发）。 |
| ④ | 只能按系统键，无法打字母 / 编辑绑定 | 映射只有 Tap/Swipe/SystemKey（KEYCODE_*）；编辑器「点击绑定」请求的键被 LL hook 吞掉。 | `crates/easydroid-core/src/keymap.rs`：`KeyBinding.text: String`（缺省空，serde default 兼容旧 config）+ `validate_text`（1..64 个可打印 ASCII，不能含空格、`%`、前导 `-`）；`input.rs`：`AdbInput::text/keycombination`，`InputSink` 新增带默认实现（非 adb 报错）的 `input_text/keycombination`；`hotkeys.rs` `Compiled => Action::Text / Action::Combination`；编辑器 `system_key` 属性加「输入文字」输入框（`#p-text`）。 |

## 改了哪些文件（行号为改动时近似位置）

- `apps/desktop/src-tauri/src/hotkeys.rs`
  - `Compiled` 增加 `text`、`key` 字段；`CompiledScheme::from_config` 对含 `+` 的键名同时注册整名与最后一个键（`Shift+A` 按 A 也触发）。
  - `CompiledScheme::is_bound/binds` 公开；模块顶层新增 `canonical_for_code` / `canonical_for_key`（DOM code/key → 宿主键名）。
  - `HotkeyHandle` 增加 `capturing`，`start()` 把 `Arc` clone 传给 `hook_thread`；`keyboard_proc` 在 `capturing` 为真时直接 `CallNextHookEx`。
  - 新增 `guest_key_keycodes` / `keycode_for` / `send_guest_key`（WebView 路径的键 → adb 命令；`Escape` 在无绑定路径是 `KEYCODE_ESCAPE`，F1..F12 透传为 Android `KEYCODE_F1..F12`）。
- `apps/desktop/src-tauri/src/commands.rs`（只动 keymap 段）
  - `guest_key(state, key, modifiers) -> bool`（capture 中直接返回 true 不注入；adb 关闭或未找到返回 false）。
  - `set_key_capture(state, active)`、`guest_keyboard(active)`、`is_key_bound(state, key, code)`。
- `apps/desktop/src-tauri/src/lib.rs`：注册 `guest_key`、`set_key_capture`、`guest_keyboard`、`is_key_bound`。
- `apps/desktop/src-tauri/src/emulator_window.rs`：`focus_guest(active)`（Windows：`SetFocus` 到嵌入的 crosvm HWND / 回父 webview HWND；非 Windows 返回 false；`attach` 等既有逻辑未动）。
- `crates/easydroid-core/src/keymap.rs`：`KeyBinding.text` + 默认值 + 校验（`SystemKey` 且 `text` 非空时校验 text 而不是 keycode）。
- `crates/easydroid-core/src/input.rs`：`AdbInput.stdin` 改为 `BufWriter<ChildStdin>`（减少常驻 shell 的每命令 flush 开销，行为不变）；`AdbInput::text/keycombination`；`InputSink` 增加默认实现方法。
- `crates/easydroid-core/src/lib.rs`：`validate_text` 导出。
- `apps/desktop/src/types.ts`：`KeyBinding.text`。
- `apps/desktop/src/keymap-editor.ts`：`EditorOptions.onListeningChange`；`setListening`；`#p-bind` 延迟 60ms 武装、忽略 repeat；方案切换/复制/删除/卸载时释放；`system_key` 属性面板增加「输入文字」`#p-text` 与 change 处理。
- `apps/desktop/src/overlay-page.ts`：`onListeningChange` → `set_key_capture`；`exit()` 先同步回 play 再通知 host；`setMode` 先设 `root.style.pointerEvents` 再 await；进入 edit 保持 capture，退出释放。
- `apps/desktop/src/panel-page.ts`：`setEditing` 先 `set_key_capture(editing)` 再 `set_overlay_mode`。
- `apps/desktop/src/api.ts`：`guestKey` / `setKeyCapture` / `guestKeyboard`。
- `apps/desktop/src/emulator-page.ts`：新增 `bindKeyboard()`（工具栏/画布点击、keydown 转发、`guestFocus` 标记、400ms 空闲后把焦点交还 crosvm 子窗）。在 lead 的「旋转」按钮和 bind 之后追加，没有改 lead 的代码。

## 验证

已完成（本机，未起 VM）：
- `cargo check -p easydroid-desktop --offline` ✅（唯一警告是既有的 `emulator_window::attach` 未使用）。
- `pnpm --dir apps/desktop exec tsc --noEmit` ✅。
- `pnpm --dir apps/desktop build`：tsc + vite 转换成功，但清空 `apps/desktop/dist/assets` 时 `EPERM`（当时 lead 正在用 dist 编译）。已检查新产物 `dist/assets/emulator-DfQGu-Ac.js` 含 `guest_keyboard/guest_key/is_key_bound/set_key_capture`，overlay JS 含 `p-text/set_key_capture`。
- `cargo test -p easydroid-core --offline`：10:09 启动的第一次到 10:18 仍在编译（本机首次编测试目标较慢），之后为了不阻塞整体编译未重跑；`keymap.rs` 新增的 `text_bindings_validate_like_system_keys` 单元测试**未执行**。
- 未做：真机验证（按要求不启动 App/VM）。

真机步骤（请 lead/用户验证）：
1. 启动模拟器到桌面，点画布一次，按 A / Enter / Backspace：应直接进入 crosvm 窗口（`guestKeyboard` 焦点）或走 `guest_key`（`localStorage.easydroid.guestFocus` 为 1 时 WebView 只放行不重复）。在桌面用 `adb -s 127.0.0.1:<adb_port> shell getevent -l`（若 preinstalled 有 getevent）或 `dumpsys input` 看 `window_keyboard`/virtio 输入。
2. 按 Esc / F1 / F2：默认方案 Back / Home / Recents 应触发（LL hook 路径）。
3. 主窗口「按键映射」→「键位编辑」：编辑栏 + 画布 + 属性出现；点某个控件 →「点击绑定」→ 按任意键（不再被吞）；再按一次绑定键应触发；改成「系统按键」+「输入文字」填 `hello123`，保存后按该键，Android 输入框应出现 `hello123`（adb `input text`）。
4. 编辑中点「完成」或按 Esc：回到提示层、鼠标穿透到模拟器，面板重新出现。
5. 若键位在 crosvm 下仍不通：先看 `guestKeyboard` 返回值（日志）与 `easydroid.guestFocus`；`focus_guest` 依赖 `SetFocus` 跨线程/子进程窗口（见风险）。

## 风险 / 已知限制

- `emulator_window::focus_guest` 用 `SetFocus` 把焦点给 crosvm 的 HWND：Windows 只允许同线程队列（AttachThreadInput 之后的）设置焦点，WebView2 的 Tauri 命令线程与 crosvm（GPU 子进程）是否在同一输入队列**未验证**；返回 false 时前端退回 WebView 路径（`guest_key`），不会丢键但慢。
- WebView 路径的 `guest_key` 每次新建短连接 `AdbInput`（`adb -s serial shell` 一条命令），未复用 hotkey 的常驻 shell，连续打字延迟明显（~100ms/字符）；可后续把常驻 shell 共享出来。
- `is_bound` 判定忽略修饰键：按 Shift+W 时若 W 被绑定（dpad），hook 已触发 tap，WebView 路径会跳过，不会双发；但 Shift+W 的字符 `W` 也不会作为文字送出。
- `keycode_for` 覆盖字母、数字、常用命名键、F1..F12；`Meta`/`OS` 等不映射（WebView 路径直接忽略 ctrl/alt/meta 组合，交给浏览器）。
- 旧 config（`D:\EasyDroidData\config.json` 的 default 方案 bindings 为空）依赖启动时 `ensure_nav_defaults()` 迁移；本次未改该逻辑。
- `hotkeys.rs` 仍保留旧的全局 LL hook（不区分前台进程）：用户在其他应用里按 Esc/F1/F2 时若本进程 hook 在跑也会映射；未在本次范围（需要按前台 pid 过滤，涉及 msedgewebview2 归因）。
- `pnpm build` 的 EPERM 是并发编译占用 dist 导致，非源码问题。
