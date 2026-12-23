# Changelog

All notable changes to Tern. Newest first.

## 0.4.0

- For agents and AI IDEs: `tern --headless [--json] <url>` loads a page in a hidden window with
  its own throwaway profile and prints the title, address and visible text. `tern --mcp` is a
  small MCP server on stdin/stdout with one tool, `fetch_page`, so an agent can read web pages
  through Tern. Neither mode touches your profile, settings or history.
- New CAPTCHA helper (Settings -> Privacy -> Auto-tick CAPTCHA boxes, on by default): clicks the
  "I am human" box in Cloudflare Turnstile, Google reCAPTCHA and hCaptcha when it shows up. It
  cannot solve picture puzzles.
- Silent Tern's tab strip now shows the silent bird icon like normal Tern, not the words
  "Silent Tern" (the tooltip still says it).
- Silent Tern's start page icon no longer has a box outline.
- Dragging now shows the veil at once and only fades it out on release, so no slightly different
  shade flashes at the bottom bar while dragging.
- Fixed: Tern Assistant reading the page you are on now handles the page data correctly.

## 0.3.12

- Fixed Silent Tern dragging: the page used the normal dark veil colour, which left dark bars
  at the top/bottom and a lighter box around the icon. The page veil now takes the exact colour
  of the window's veil (Silent Tern's own #161616), so the whole window fades as one piece.

## 0.3.11

- The Tern icon in the middle of the window while dragging is bigger again (116 px).

## 0.3.10

- Fixed: while dragging, the Tern icon in the middle shifted a few pixels to the right (and back
  on release) when scrollbars were shown. During the drag a scrollbar now just turns invisible
  and its strip takes the veil colour, without changing the page width, so the icon stays put.

## 0.3.9

- Scrollbars are now hidden on every page by default: pages scroll with the mouse wheel.
- New setting "Show scrollbars" (Settings -> Appearance) brings them back at any time.
- While the window is dragged the scrollbar goes away together with the fading veil.
- Fixed: scrollbars kept showing during a slide in some pages; the hide is now on the whole
  page from the first moment it loads.

## 0.3.8

- The Tern icon shown in the middle of the window while dragging is bigger (84 px).
- Scrollbars are hidden while pages slide (switching, opening and closing tabs) instead of
  gliding across the screen.

## 0.3.7

- Tern now lives at github.com/heronprojects/tern; updates come from there.

## 0.3.6

- Fixed: dragging the window by the empty tab bar (and resizing it from the edges) did not move
  the window. Tern now moves and resizes the window itself with the mouse, and the drag veil
  stays on for the whole drag.
- Opening Silent Tern now closes the normal Tern: Tern and Silent Tern are separate modes.
  Assistant searches still use the hidden Silent Tern without closing anything.

## 0.3.5

- Tern Assistant can now read the website you are looking at, if you allow it: the first time the
  panel opens it asks "Give Tern Assistant access to the websites you're viewing?" - Yes or No.
  Ask it about the page or how to do something on it and it answers from the page text. The text
  only goes to the local model and is never kept.
- The eye button in the assistant panel title bar switches website access on or off at any time.

## 0.3.4

- Notifications (like "Vault deleted" or "Copied") now fade out the same way they fade in,
  instead of disappearing at once.

## 0.3.3

- Tern Assistant: asking it to open a website now asks you where it should open - pick "Open in
  Tern" for a normal tab or "Silent Tern" for the private window. Nothing opens on its own.
  Searches still run in the background in Silent Tern.

## 0.3.2

- Fixed: after a laggy click the window could stop being draggable (and resizable) until Tern was
  restarted. Dragging now goes straight to Windows without a one-shot flag that could get stuck,
  and a drag request that arrives after the mouse button is already released is ignored.
- The drag veil stays on while the window is actually being dragged and fades out on release.
- Tern Assistant searches no longer show Silent Tern at all: the search runs in a completely
  hidden Silent Tern (no window, no taskbar button). Opening Silent Tern yourself still shows it.

## 0.3.1

- Fixed: the Updates page (tern://update) showed an empty box while there was no new version.

## 0.3.0

First public release of Tern.

- Built-in updater: open tern://update, click "Check for update", then "Download update" and
  Tern closes and starts again with the new version by itself. Tern also checks quietly once
  a few seconds after start and tells you when something newer is out.
- Tern Assistant: a small AI that runs only on your PC (IBM Granite 4.2 3B through llama.cpp).
  It answers by itself, opens websites and searches in Silent Tern, and never saves your messages.
- Silent Tern: a separate black-and-white window that sends everything through Tor, starts with
  a fresh throwaway profile and a new fake computer identity every time, and keeps nothing.
- Tern Passwords: saved logins in an encrypted vault (PBKDF2-HMAC-SHA256 + AES-256-GCM with one
  master password that is never stored). Fills in sign-in forms and can be reset by forgetting
  the master password, which deletes every saved login for good.
- Smooth page slides when switching tabs or opening a new one, pages slide out when a tab is
  closed, new tabs grow into the strip, and dragging the window fades to the theme colour with
  the Tern icon in the middle.
- Privacy and security: tracker blocking, no telemetry, no accounts, Silent Tern for anything
  the assistant opens, and an encrypted password vault.
- Keyboard first: Ctrl+L address bar, Ctrl+T new tab, Ctrl+F find, Ctrl+R reload, Ctrl+Shift+N
  Silent Tern, Ctrl+Shift+A Tern Assistant, H / L back and forward.
- A right click inside a page opens a small menu with Inspect (WebView2 developer tools).

## 0.2.0

Internal version: Silent Tern, Tern Assistant, Tern Passwords.

## 0.1.0

First working build: tabs, address bar, history, bookmarks, settings.
