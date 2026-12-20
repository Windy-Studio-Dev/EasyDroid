# EasyDroid example patches

Self-contained examples of the `patch.json` + unified-diff format. They are
validated by CI but never applied by the host or automatically mixed into a
built image.

- `native-bridge-props-houdini/` – sets `ro.dalvik.vm.native.bridge` for a
  disposable Houdini-enabled test image.

Real patches should live at `patches/<id>/` with their own tests and
reproduction notes.

SPDX-License-Identifier: GPL-3.0-or-later