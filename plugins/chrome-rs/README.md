# chrome-rs (experimental offline component)

Originally part of [Lemxy/WinRust](https://github.com/Lemxy/WinRust), retained as an experimental component in [WinRust Offline](../../README.md). It is excluded from the installer and is not build-verified here because its locked dependencies are unavailable in the local cache.

The component uses an HTML parser, CSS/layout engine, embedded QuickJS and CPU rendering. This fork removes the HTTP transport and starts on `about:blank`. HTTP/HTTPS requests, remote resources and script networking fail; local `file://`, `data:`, `about:` and local `view-source:` pages remain available.

Local page exports are retained:

```powershell
chrome-rs --snap page.html out.png
chrome-rs --pdf page.html out.pdf
```

The Print command uses the same PDF writer. Unit tests, self-test commands, test fixtures, archived-page replay and regression/benchmark commands have been removed.

See [ARCHITECTURE.md](ARCHITECTURE.md) for the rendering pipeline. [ROADMAP.md](ROADMAP.md) is historical upstream documentation and can describe features unavailable in this fork. The original MIT / Apache-2.0 license terms still apply.
