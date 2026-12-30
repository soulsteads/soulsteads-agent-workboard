# Same executable native desktop preview (Linux)

The ordinary `./build.sh` (or `./build.sh --headless`) and existing release and container builds remain headless. `soulsteads-workboard app` resolves the local console and prints browser guidance, without searching for or running a separate desktop helper. The normal web/CLI, foreground setup and service commands remain available.

On a Linux graphical build host, install Rust 1.100, Git, Python 3, native C build tools and the GTK 3, WebKitGTK 4.1 (WebKit 2.40+), libsoup 3 and ordinary Tauri development prerequisites. From a clean tracked source checkout, explicitly build or install the same named executable:

```bash
./build.sh --native-desktop --install-dir /absolute/install/bin
```

Start Workboard with the normal private foreground setup (`soulsteads-workboard setup --foreground`) or an already configured service. Run the installed `soulsteads-workboard app` from your graphical session, or use its local browser URL. The app never starts or stops a service and uses no bundled browser, Node runtime or second Soulsteads executable. The native build requires OS WebKit runtime libraries. A normal headless build does not.

The separate GUI manifest is generated from the unchanged ordinary `Cargo.toml` in a private staged copy. It uses the reviewed GUI `Cargo.lock` and the reviewed shared Linux Platform staging source at `bf6b3bf2` with an independently pinned Git archive SHA-256. The common staging helper is extracted only from the verified archive. This is a source-build preview pending actual native GUI qualification, not a published GUI archive. Existing release pins/assets, headless dependency lock, and default Bash installer selection are unchanged. The source stage requires a clean Git checkout; ordinary source archive/headless builds do not. Missing system prerequisites cause a clear refusal, not a silent system package install or fallback.

Native macOS integration and published GUI assets remain separate qualification work. No automatic app or service activation is added.
