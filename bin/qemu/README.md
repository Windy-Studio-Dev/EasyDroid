# bin/qemu

Place the Android Emulator package here for a portable or release build.

Expected layout (the contents of Google's emulator-windows_x64-*.zip,
with its top-level emulator/ folder kept):

    bin/qemu/
      emulator.exe
      liblibprotobuf.dll
      libandroid-emu-*.dll
      lib64/
      bin64/
      qemu/windows-x86_64/qemu-system-x86_64-headless.exe

uild.rs copies the DLLs and lib64/in64 next to the built executable so
the app also runs straight out of 	arget/release. At runtime the app looks for
the package under the data directory (`%LOCALAPPDATA%\EasyDroid\emulator`) and
downloads it on first use if absent.

This directory is intentionally empty in git; the package is never committed.