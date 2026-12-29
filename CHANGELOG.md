# Changelog

All notable changes to Tern. Newest first.

## 0.6.1

- The data folder is now `%APPDATA%\Tern` again. The old `%APPDATA%\rqute` folder is moved to
  `%APPDATA%\Tern` on the first start, so tabs, history, logins, settings and themes come with
  it. Themes are read from `%APPDATA%\Tern\themes`.

## 0.6.0

- **Custom themes:** put `.json` theme files in `%APPDATA%\Tern\themes` and choose one in
  Settings -> Themes. A theme can change the colours of the window and built-in pages and add
  CSS to restyle the interface. The folder is created for you, and the Themes card has Refresh
  and Open folder buttons.
- Themes are visual only. Tern refuses any theme that contains `url()`, `@import`, `@font-face`,
  `image-set()`, network addresses, HTML tags or backslash escapes, so a theme cannot run code
  or load anything from the internet. Refused files are listed with the reason.
- New guide **THEMES.md**: warning, every field, every colour variable, selectors and a
  ready-made prompt to give to a coding AI agent.

## 0.5.4

- **The made-up PC of Silent Tern is gone.** Inventing the processor, memory, screen, graphics card,
  device and voice lists and fingerprint noise was what websites' security checks kept looping
  on. Websites now see the real computer, as they did with the made-up PC switched off; the Tor
  connection, the fresh profile per start and the English language stay as they were.
- Silent Tern still draws a **new time zone at every start** (and with **New identity**), so two
  visits are not tied together by the clock. The start page shows which time zone is in use.
- The "Made-up PC" switch in Silent Tern's settings is gone with it; an old settings file keeps
  working.

## 0.5.3

- **Fixed: the made-up PC of Silent Tern gave itself away.** Websites that look for a masked browser
  found replaced functions with the wrong shape (wrong number of arguments, a getter without a
  name), browser features that had simply been removed, empty device and voice lists, graphics
  values answered before the page had asked, and a made-up Chrome name in front of an engine that
  everything else said was Edge. The made-up PC now keeps the engine's own name, leaves every
  browser feature in place and only changes what would identify this computer: processor count,
  memory, screen size, graphics card, canvas and audio fingerprints, device and voice lists,
  battery and WebGPU.

## 0.5.2

- **Fixed: endless security checks in Silent Tern.** A website and its check went through different
  Tor routes, so the check saw another visitor than the website. Now everything a website loads
  shares one route, and it stays the same while you are there.
- New in the menu left of the address: **New Tor route for this website**. Silent Tern also offers
  it when a check keeps repeating. Websites that block Tor completely still need an exception.
- The made-up PC of Silent Tern is now always a Windows PC and can be switched off.
- **Silent Tern has its own settings:** website exceptions, made-up PC, trackers, downloads, search
  engine and look. The website exceptions moved there from the normal settings.
- Silent Tern also has its own tutorial, a main menu, **New identity**, and downloads if you allow them.
- Tabs are wide and all the same width. They only get smaller when the strip is full.

## 0.5.1

Small hotfix.

- The bar at the bottom of the start page is tidier: what already has a button in the toolbar is gone.
- "Recently visited" moved from the start page to the top of the history as "Latest viewed" (the
  last 5 pages). Every visited page is listed below it.
- Removing a download asks first and says that the file itself is not deleted.

## 0.5.0

- **Website permissions:** camera, microphone, location, notifications, clipboard, pop-ups, automatic
  downloads and more, each Allow, Block or Ask per website. Websites ask in a bar above the page;
  click the symbol left of the address to change them, or Settings -> Permissions.
- **Download manager** (`tern://downloads`, Ctrl+J): progress, pause, resume, cancel, open, show in
  folder. Files go to `C:\Download` unless you choose another folder in Settings -> Downloads.
- **Profiles:** separate history, bookmarks, cookies, permissions, settings, passwords and tabs.
  Switch in the bar at the bottom or in Settings -> Profiles.
- **Shortcuts** (`tern://shortcuts`, Ctrl+Shift+D adds the current website) with folders and drag and
  drop, also on the start page.
- **Privacy dashboard** (`tern://privacy`): blocked trackers, cookies and storage per website.
- **Silent Tern website exceptions** (Settings -> Silent Tern): chosen websites use your normal
  connection instead of Tor and see your real IP address. Everything else keeps using Tor. If a
  website keeps repeating its security check, Silent Tern offers to add it.
- **Developer tools:** F12, page information and the engine task manager in the new main menu.
- The start page and a tutorial (`tern://tutorial`) open at every start next to your restored tabs.
  The tutorial can be turned off in Settings -> Search and startup.
- Pop-ups that open without a click now ask first.
- The CAPTCHA helper no longer runs in Silent Tern.
- Background tabs now sleep after 60 seconds (Settings -> Tabs and memory): the page stays exactly
  as it is, but it is frozen and the engine can let go of its memory. Pinned tabs, tabs with sound
  and tabs with a running download stay awake.
- Unloading a tab no longer loses its Back/Forward pages or its scroll position, and tabs with
  text you typed are not unloaded.
- A minimized Tern stops drawing and uses less memory. Pages no longer lay out again for it.
- New page `tern://memory`: what every part of Tern uses, including all engine processes.
- Fixed: a tab that had played music for a while could be unloaded in the pause between two songs.

Credits to beta (1542993046549831817) for finding some bugs I forgot about.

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
