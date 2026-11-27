# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Allow ``python -m easydroid_reports`` to invoke the command-line tool."""

from .cli import main

if __name__ == "__main__":
    raise SystemExit(main())