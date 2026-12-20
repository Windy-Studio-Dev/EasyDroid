; SPDX-License-Identifier: GPL-3.0-or-later
; Copyright (c) 2026 EasyDroid contributors
;
; NSIS hooks for the EasyDroid installer.
;
; Goal: a user who has never enabled Hyper-V should not have to learn what
; "Windows Hypervisor Platform" is. The installer:
;
;   1. Checks whether VT-x/AMD-V is enabled in firmware. If not, it cannot be
;      fixed from software, so we tell the user exactly which BIOS setting to
;      change instead of letting the app fail later.
;   2. Enables HypervisorPlatform + Hyper-V and sets hypervisorlaunchtype=auto
;      when they are missing. These are DISM operations and need elevation; the
;      per-user install mode cannot do them, so we skip and tell the app to
;      offer the in-app one-click fix instead.
;   3. Creates desktop and Start-menu shortcuts, and leaves user data (the
;      multi-gigabyte images) alone on uninstall/reinstall.

!macro NSIS_HOOK_PREINSTALL
  ; --- Detect firmware virtualization -------------------------------------
  ; Win32_Processor reports VT-x/AMD-V exposure. Absence means the user must
  ; change a BIOS setting; there is nothing the installer can do about it.
  nsExec::ExecToStack 'powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "if ((Get-CimInstance Win32_Processor | Select-Object -First 1).VirtualizationFirmwareEnabled) { exit 0 } else { exit 1 }"'
  Pop $0
  Pop $1
  StrCmp $0 "0" easydroid_cpu_ok
    MessageBox MB_ICONEXCLAMATION|MB_OK "检测到 CPU 虚拟化未在 BIOS/UEFI 中开启。$\r$\n$\r$\nEasyDroid 需要它才能使用硬件加速。$\r$\n$\r$\n请在开机时进入 BIOS/UEFI 设置，开启 Intel VT-x 或 AMD-V（通常名为 Virtualization Technology），保存后重新安装。$\r$\n$\r$\n安装将继续，但模拟器会以软件模式运行（很慢）。"
    Goto easydroid_cpu_done
  easydroid_cpu_ok:
  easydroid_cpu_done:

  ; --- Enable the Windows hypervisor (needs elevation) --------------------
  ; `installMode both` may be running per-user, where DISM would fail. Probe
  ; for elevation first and only then attempt the change.
  UserInfo::GetAccountType
  Pop $2
  StrCmp $2 "Admin" easydroid_elevated
    DetailPrint "未以管理员身份运行：跳过自动开启 Hyper-V（可在应用内一键开启）。"
    Goto easydroid_hyperv_done
  easydroid_elevated:
    DetailPrint "正在检查 Windows 虚拟机监控程序平台..."
    nsExec::ExecToStack 'powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$s=(Get-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform).State; if ($s -ne \"Enabled\") { exit 1 } else { exit 0 }"'
    Pop $0
    Pop $1
    StrCmp $0 "0" easydroid_hyperv_done
      DetailPrint "正在开启 Windows 虚拟机监控程序平台（可能需要几分钟）..."
      nsExec::ExecToLog 'dism /Online /Enable-Feature /FeatureName:HypervisorPlatform /All /NoRestart'
      nsExec::ExecToLog 'dism /Online /Enable-Feature /FeatureName:Microsoft-Hyper-V-All /All /NoRestart'
      nsExec::ExecToLog 'bcdedit /set hypervisorlaunchtype auto'
      MessageBox MB_ICONINFORMATION|MB_OK "已开启硬件加速所需功能。$\r$\n$\r$\n首次使用前请重启电脑，否则模拟器只能以软件模式运行。"
  easydroid_hyperv_done:
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; --- Shortcuts ----------------------------------------------------------
  ; The Tauri NSIS template already creates Start-menu and desktop shortcuts
  ; when the user leaves the default boxes ticked; these are the ones we always
  ; want so a "silent-ish" install still leaves something clickable.
  CreateShortcut "$DESKTOP\EasyDroid.lnk" "$INSTDIR\EasyDroid.exe" "" "$INSTDIR\EasyDroid.exe" 0
  CreateDirectory "$SMPROGRAMS\EasyDroid"
  CreateShortcut "$SMPROGRAMS\EasyDroid\EasyDroid.lnk" "$INSTDIR\EasyDroid.exe" "" "$INSTDIR\EasyDroid.exe" 0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; --- Keep user data -----------------------------------------------------
  ; The Android images live in the user's data directory, not in $INSTDIR.
  ; Nothing to delete here; this hook exists to document the intent so a future
  ; contributor does not add a blanket RMDir of the data folder.
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$DESKTOP\EasyDroid.lnk"
  Delete "$SMPROGRAMS\EasyDroid\EasyDroid.lnk"
  RMDir "$SMPROGRAMS\EasyDroid"
!macroend
