<p align="center">
  <img src="assets/icon.svg" alt="Tern" width="112" height="112">
</p>

<h1 align="center">Tern</h1>

<p align="center">A small, fast, keyboard-first web browser for Windows that puts <b>privacy</b> and <b>security</b> first.</p>

---

Tern is a tiny browser written in Rust. It is built to feel quiet: flat and sharp, one window,
a handful of keys, and no clutter. On top of that it adds privacy tools that usually take five
extensions and a VPN to get right, and they are simply part of the window:

- **Silent Tern** for anything that should leave no trace
- **Tern Assistant**, a small AI that lives on your own computer
- **Tern Passwords**, an encrypted vault for your logins
- **No telemetry, no accounts, no ads, no "sign in to sync"**

## Privacy & security

Tern collects nothing. There is no analytics, no crash reporting, no user ID and no phone
home apart from one small update check described below.

### Silent Tern

Silent Tern is a separate window with its own black-and-white look. It is completely sealed off
from your normal Tern:

- Every connection goes through **Tor**, nothing else.
- It starts with a **throwaway profile** and deletes it when it closes.
- On every start it draws a **new time zone** (and speaks English), so the clock does not tie two
  visits together. Your screen, graphics card and processor are not faked: invented hardware only
  made websites' security checks repeat.
- Every website gets **its own Tor route**, shared with everything it loads. You can ask for a new one.
- It blocks permissions and tracking, it only opens encrypted sites, and downloads are off until you
  allow them.
- Nothing you browse is saved: no history, no cookies, no passwords, no assistant. Only its own
  settings are kept, with the website exceptions you add (those use your normal connection).
- Anything the assistant opens or searches opens in Silent Tern, never in your normal tabs.

### Tern Assistant

Tern Assistant is a small language model that runs **entirely on your computer** with
[llama.cpp](https://github.com/ggml-org/llama.cpp): IBM Granite 4.2 3B, downloaded once
(2.1 GB) and run offline.

- **Your messages never leave the PC.** There is no cloud, no API key and no account.
- **Nothing is saved.** The chat lives only in memory while the panel is open. Closing Tern
  forgets it, and closing the panel shuts the AI process down completely.
- The model cannot see your files, history, passwords or settings, and it cannot run programs.
  The first time you open the panel it asks **"Give Tern Assistant access to the websites you're
  viewing?"** - say Yes and it can read the page in your current tab, so you can ask about that
  page or how to do something on it (the text only goes to the local model and is never kept).
  The eye button in the panel turns that on or off at any time.
- Its answer is forced into a fixed form with four actions: answer, open a website, search, or
  open a browser page. Tern checks every action again, so the worst a confused model can do is
  say something silly or offer a public website - and it never opens anything until you pick
  "Open in Tern" or "Silent Tern".
- It answers questions itself (facts, maths, explanations), and when it needs something current
  it tells you what it knows and opens a live search in Silent Tern in the background.

### Tern Passwords

A built-in password manager with one master password:

- **Encrypted vault:** PBKDF2-HMAC-SHA256 (150,000 rounds) key derivation followed by
  AES-256-GCM through Windows CNG. Only a salt, a nonce and ciphertext ever touch the disk.
- **The master password is never stored.** Tern cannot recover it.
- While unlocked, Tern fills saved logins into sign-in forms and remembers new logins when
  you sign in.
- Forgot the master password? Reset the vault - and lose every saved login with it.

### More privacy defaults

- Tracker blocking for well-known ad and analytics hosts.
- CAPTCHA helper (on by default, Settings -> Privacy): clicks the "I am human" box in Cloudflare
  Turnstile, Google reCAPTCHA and hCaptcha when it shows up. It does not solve picture puzzles.
- A clean, minimal profile; session restore keeps your tabs, nothing more.
- Only two hosts are ever contacted on its own: **api.github.com** (a version check) and
  **github.com** (to download an update). Nothing about the computer is sent.

## Updates

Tern updates itself. Open **`tern://update`**:

1. Click **Check for update**. Tern asks GitHub for the newest release.
2. If something newer is out, read the release notes and click **Download update**.
3. Tern downloads `tern.exe` from the release, checks its SHA-256, then **closes and starts
   again with the new version by itself**. Your tabs come straight back.

Tern also checks quietly once a few seconds after start and tells you when a new version is
waiting. The changelog is shown on the same page and in [CHANGELOG.md](CHANGELOG.md).

## Everyday use

- **Tabs** in a quiet strip: drag to reorder, right-click for a menu, middle-click to close.
- **Address bar** with suggestions from history and bookmarks; type an address or a search.
- **Built-in pages** as real addresses: `tern://start`, `tern://settings`, `tern://history`,
  `tern://bookmarks`, `tern://passwords`, `tern://update`.
- **Find bar** (Ctrl+F), zoom shown in the status bar, right-click -> Inspect for the WebView2
  developer tools.
- **Clean pages:** scrollbars are hidden by default (the mouse wheel scrolls); Settings ->
  Appearance -> "Show scrollbars" turns them back on.
- **Custom themes:** put `.json` files in `%APPDATA%\Tern\themes`, then pick one in Settings -> Themes. A theme can change colours and add CSS to the window and built-in pages. Themes are visual only and cannot load anything from the internet. The full guide, with a prompt for AI coding agents, is in [THEMES.md](THEMES.md).
- **Silent Tern** window with its own taskbar button, tray-free and always separate.
- Light/dark theme that follows Windows, interface scaling, compact mode.

### Keyboard

| Keys | Action |
| --- | --- |
| `Ctrl+T` / `Ctrl+W` | New tab / close tab |
| `Ctrl+Shift+T` | Reopen last closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+L` | Address bar |
| `Ctrl+F` | Find in page |
| `Ctrl+R` / `F5` | Reload |
| `Alt+Left` / `Alt+Right`, `H` / `L` | Back / forward |
| `Ctrl+D` | Bookmark this page |
| `Ctrl+Shift+A` | Tern Assistant |
| `Ctrl+Shift+N` | Silent Tern |
| `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` | Zoom in / out / reset |
| `yy` | Copy the current address |
| `F11` | Fullscreen |
| `Ctrl+Q` | Quit |

Every shortcut can be changed in Settings -> Keyboard.

## Download

Grab the newest `tern.exe` from the [Releases](https://github.com/heronprojects/tern/releases) page and run it. Tern is portable
and needs no installer; your profile lives in `%APPDATA%\Tern` (data you add yourself: settings,
history, bookmarks, and the encrypted password vault).

**Requirements:** Windows 10 or newer (x64) and the Microsoft Edge WebView2 Runtime (already
installed on Windows 11 and most Windows 10 computers). Silent Tern and Tern Assistant need a
processor with AVX2 and 8 GB of memory; they are optional - everything else works without them.

## For agents: CLI and MCP

Tern works headless for scripts, AI IDEs and agents. Both modes run in a hidden window with a
throwaway profile in `%TEMP%` (your profile, settings and history are never touched) and print
to stdout.

```powershell
# Load a page and print its title, address and visible text
tern.exe --headless https://example.com

# Same, as one JSON line: { "url", "title", "text" }
tern.exe --headless --json https://example.com

# A small MCP server on stdin/stdout (JSON-RPC); it offers one tool: fetch_page(url)
tern.exe --mcp
```

Example MCP client config: `"command": "C:\\path\\to\\tern.exe", "args": ["--mcp"]`.

## Building from source

You need the Rust toolchain and the MSVC build tools.

```powershell
cargo build --release
.\target\release\tern.exe
```

- `cargo test` runs the unit tests (URL rules, password vault round trip, icon, page rendering).
- The icon is drawn by code (`src/icon.rs`); there are no image files in the browser itself.

The code lives in a few small modules: `main.rs` (window, tabs, layout), `pages.rs` (built-in
pages), `assistant.rs` and `tools.rs` (local AI, downloads), `passwords.rs` (vault),
`persona.rs` and `tor.rs` (Silent Tern), `update.rs` (updater), `memory.rs` (the `tern://memory`
page), `trail.rs` (Back/Forward of unloaded tabs), `permissions.rs`, `downloads.rs`, `profiles.rs`,
`shortcuts.rs`, `privacy.rs`, `exceptions.rs` and `router.rs` (Silent Tern website exceptions), and
`features.rs` (connects these with the window).

## License

Tern is shared as source so you can read it, build it and learn from it.
