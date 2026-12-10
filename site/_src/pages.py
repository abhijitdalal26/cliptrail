"""Bodies of the non-docs pages."""

def shot(name, alt, cls="", eager=False, w=1920, h=1200):
    load = 'loading="eager" fetchpriority="high"' if eager else 'loading="lazy"'
    return (f'<img class="only-light {cls}" src="{{{{R}}}}assets/screens/{name}-light.webp" width="{w}" height="{h}" alt="{alt}" {load} decoding="async">'
            f'<img class="only-dark {cls}" src="{{{{R}}}}assets/screens/{name}-dark.webp" width="{w}" height="{h}" alt="{alt}" loading="lazy" decoding="async">')

HEAT = "".join(f'<i class="l{lvl}"></i>' if lvl else "<i></i>" for lvl in [
    0,0,0,0,0,0,0, 0,0,0,0,0,0,0, 0,0,1,0,0,0,0, 0,1,0,0,1,0,0, 0,0,0,0,0,0,0, 1,0,1,0,0,1,0,
    1,2,1,0,1,0,0, 0,1,2,1,2,1,0, 2,1,0,2,1,0,0, 0,2,3,1,2,2,1, 1,1,0,2,3,1,0, 2,3,2,1,2,0,1,
    1,2,3,2,4,1,0, 3,2,1,3,2,2,1, 2,4,3,2,3,1,1, 3,2,4,3,0,0,0])

CHECK = '<span class="chk">{{i:check}}</span>'
TODO = '<span class="chk todo">{{i:dash}}</span>'

INDEX = r"""
<section class="hero">
  <div class="wrap">
    <div class="hero-copy">
      <a class="badge" href="{{R}}changelog.html"><span class="dot"></span>v0.2.0: Send to my phone <span class="arrow">→</span></a>
      <h1 class="h1">Your clipboard,<br><span class="grad">everywhere, forever.</span></h1>
      <p class="lede">{{B}} keeps a searchable clipboard history on your device. Choose whether to share an entire history with a paired device or send one selected item. Open source, no account, no telemetry.</p>
      <div class="hero-cta">
        <a class="btn btn-primary btn-lg" href="{{R}}download.html" data-os-cta>{{i:download}}<span data-os-cta-label>Download {{B}}</span></a>
        <a class="btn btn-lg btn-ghost" href="{{REPO}}">{{i:github}}Star on GitHub</a>
      </div>
      <div class="platform-row" aria-label="Platform support">
        <span class="pill"><span class="status-dot ok"></span><b>Windows</b></span>
        <span class="pill"><span class="status-dot ok"></span><b>Linux</b></span>
        <span class="pill"><span class="status-dot"></span><b>Android</b> APK</span>
        <span class="pill"><span class="status-dot exp"></span><b>macOS</b> experimental</span>
      </div>
    </div>
    <div class="showcase">
      <div class="window window-main">""" + shot("dashboard", "The {{B}} dashboard: a sidebar of kinds and apps, a calendar heatmap, a day-by-day timeline of clips and a preview of the selected code clip.", eager=True) + r"""</div>
      <div class="window-float">""" + shot("picker", "The quick picker: a search box, kind tabs and a list of recent clips with Ctrl+1 to Ctrl+9 quick-paste hints.", w=1200, h=891) + r"""</div>
      <span class="callout-tag t1">{{i:keyboard}}<kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Space</kbd> from any app</span>
      <span class="callout-tag t2">{{i:lock}}Synced end-to-end encrypted</span>
    </div>
  </div>
</section>

<section class="section-tight demo" id="demo">
  <div class="wrap">
    <div class="window demo-video">
      <video controls playsinline preload="none" width="1920" height="1080" poster="{{R}}assets/video/cliptrail-launch-poster.webp" aria-label="{{B}} launch video: copy on one device, paste on another, search everything you copied and ask your AI assistant about it.">
        <source src="{{R}}assets/video/cliptrail-launch.mp4" type="video/mp4">
      </video>
    </div>
  </div>
</section>

<section class="section-tight">
  <div class="wrap">
    <div class="steps">
      <div class="step"><span class="num">1</span><h2>Copy like you always do</h2><p>{{B}} saves every copy in the background and works out what it is: a link, code, a colour, an image.</p></div>
      <div class="step"><span class="num">2</span><h2>Summon the picker</h2><p>Press the hotkey in any app and type a few letters. Search runs over years of history as you type.</p><span class="keys"><kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Space</kbd></span></div>
      <div class="step"><span class="num">3</span><h2>Press Enter</h2><p>The clip goes straight into the app you were in. <kbd>Shift</kbd> <kbd>Enter</kbd> pastes it as plain text.</p><span class="keys"><kbd>Enter</kbd></span></div>
    </div>
  </div>
</section>

<section class="section section-alt" id="features">
  <div class="wrap">
    <div class="section-head">
      <span class="eyebrow">Features</span>
      <h2 class="h2">Every copy, kept, sorted and one keystroke away.</h2>
      <p class="lede">Built-in clipboards forget after a few dozen items or a restart. Sync tools only move your last copy. {{B}} keeps the whole trail and makes it easy to find.</p>
    </div>
    <div class="bento">
      <div class="tile span-3">
        <span class="ico">{{i:keyboard}}</span>
        <h3>Instant picker, paste where you were</h3>
        <p>A hotkey opens a search box over whatever you're doing. Enter pastes into the previous app; <kbd>Ctrl</kbd> <kbd>1</kbd>–<kbd>9</kbd> quick-pastes the top nine; <kbd>Tab</kbd> flips through kinds.</p>
        <a class="more" href="{{R}}docs/picker.html">How the picker works →</a>
        <div class="tile-media inset">""" + shot("picker", "Quick picker listing recent clips.", cls="shot", w=1200, h=891) + r"""</div>
      </div>
      <div class="tile span-3">
        <span class="ico">{{i:sparkles}}</span>
        <h3>Smart actions for every kind</h3>
        <p>Clean tracking junk from links, copy a colour as RGB or HSL, prettify or minify JSON, wrap code in a Markdown block, dedent, join lines, change case. Each action shows a live preview.</p>
        <a class="more" href="{{R}}docs/smart-actions.html">All smart actions →</a>
        <div class="tile-media inset">""" + shot("actions", "Picker action list for a colour clip offering Copy as RGB and Copy as HSL with previews.", cls="shot", w=1200, h=891) + r"""</div>
      </div>

      <div class="tile span-2">
        <span class="ico">{{i:history}}</span>
        <h3>Unlimited history</h3>
        <p>Text, links, code, images and files, kept until you delete them, or for as long as you choose. Nothing lost after a restart.</p>
        <ul class="mini-list">
          <li>{{i:check}}Keep forever, 1 year, 90 or 30 days</li>
          <li>{{i:check}}Pinned clips are never cleaned up</li>
          <li>{{i:check}}Repeat copies bump, never duplicate</li>
        </ul>
      </div>
      <div class="tile span-4">
        <span class="ico">{{i:tag}}</span>
        <h3>Knows what you copied</h3>
        <p>Every clip is recognised on your device the moment you copy it, with no tagging and no cloud. Code gets its language (Rust, Python, TypeScript, SQL, shell and 15 more), links get their site, secrets get hidden.</p>
        <div class="kind-cloud">
          <span class="kind k-link">{{i:link}}Link</span>
          <span class="kind k-code">{{i:code}}Code</span>
          <span class="kind k-text">{{i:text}}Text</span>
          <span class="kind k-contact">{{i:contact}}Contact</span>
          <span class="kind k-color">{{i:color}}Color</span>
          <span class="kind k-file">{{i:file}}File</span>
          <span class="kind k-image">{{i:image}}Image</span>
          <span class="kind k-secret">{{i:secret}}Sensitive</span>
        </div>
        <a class="more" href="{{R}}docs/kinds.html">How classification works →</a>
      </div>

      <div class="tile span-4">
        <span class="ico">{{i:calendar}}</span>
        <h3>Travel back in time</h3>
        <p>A timeline grouped by day and a 16-week calendar heatmap. Click a day to jump straight to "that thing I copied last Tuesday", or narrow to today, 7 or 30 days, a kind or an app.</p>
        <div class="heat" role="img" aria-label="Calendar heatmap of clips per day over 16 weeks">""" + HEAT + r"""</div>
      </div>
      <div class="tile span-2">
        <span class="ico">{{i:tray}}</span>
        <h3>Lives in your tray</h3>
        <p>Recent clips, pause capture, start at login, all one click away.</p>
        <div class="tray-menu" aria-hidden="true">
          <div class="sel">Open {{B}}</div>
          <div>Quick picker <span class="k">Ctrl+Shift+Space</span></div>
          <div>Recent <span class="k">›</span></div>
          <hr>
          <div>Pause capture <span class="k">›</span></div>
          <div>Start with Windows <span class="k">✓</span></div>
        </div>
      </div>

      <div class="tile span-2">
        <span class="ico">{{i:shieldcheck}}</span>
        <h3>Safe by default</h3>
        <p>Password managers are ignored. One-time codes, API keys, private keys and card numbers are masked, kept out of search and sync, and deleted after an hour.</p>
      </div>
      <div class="tile span-2">
        <span class="ico">{{i:zap}}</span>
        <h3>Light and fast</h3>
        <p>A Rust core on SQLite with trigram full-text search. Classifying a clip takes well under a millisecond. The app uses your system's web view, not a bundled browser.</p>
      </div>
      <div class="tile span-2">
        <span class="ico">{{i:qr}}</span>
        <h3>Pair with a QR code</h3>
        <p>Pair once to choose: sync eligible history between your devices, or keep histories separate and send individual items when you choose. Both use encrypted local-network connections.</p>
        <a class="more" href="#devices">Cross-device sync →</a>
      </div>
      <div class="tile span-2">
        <span class="ico">{{i:terminal}}</span>
        <h3>Scriptable, and agent-ready</h3>
        <p>The <code>clipd</code> CLI does everything the app does (capture, search, pin, sync), so scripts can reach your history too. AI assistants can search it too, locally, <a href="{{R}}docs/ai-assistants.html">set up in one click</a>.</p>
        <a class="more" href="{{R}}docs/cli.html">clipd commands →</a>
      </div>
    </div>
  </div>
</section>

<section class="section" id="ai">
  <div class="wrap split">
    <div>
      <span class="eyebrow">AI assistants</span>
      <h2 class="h2">Ask your AI assistant what you copied.</h2>
      <p class="lede" style="margin-bottom:24px">"Find the docker command I copied yesterday." Your assistant searches your clipboard history and puts the clip back, in plain words.</p>
      <ul class="checklist">
        <li>""" + CHECK + r"""<span><b>One switch.</b> <em>Settings → AI assistants</em>, turn it on. Nothing to install or edit.</span></li>
        <li>""" + CHECK + r"""<span><b>Stays on your computer.</b> The AI app runs on the same computer and talks to {{B}} directly, no cloud in between.</span></li>
        <li>""" + CHECK + r"""<span><b>Secrets stay hidden.</b> Keys, codes and card numbers are never shown to the assistant.</span></li>
      </ul>
      <p style="margin-top:20px"><a class="btn" href="{{R}}docs/ai-assistants.html">{{i:book}}Set up your assistant</a></p>
    </div>
    <div class="ai-side">
    <div class="chat-card" role="img" aria-label="Example conversation: you ask for the Postgres connection string you copied in March and the assistant finds it with search_clips, then puts it on your clipboard with copy_to_clipboard.">
      <div class="head">{{i:sparkles}}Ask your history</div>
      <div class="msg you">Find the Postgres connection string I copied in March.</div>
      <div class="tool">{{i:search}}<span><code>search_clips</code> for "postgres", 1 to 31 March</span></div>
      <div class="msg ai">Found one from 12 March, copied from VS Code: <code>postgres://app@db.internal:5432/orders</code></div>
      <div class="msg you">Put it back on my clipboard.</div>
      <div class="tool">{{i:copy}}<span><code>copy_to_clipboard</code></span></div>
      <div class="msg ai">Done. It's on your clipboard, so press <kbd>Ctrl</kbd> <kbd>V</kbd>.</div>
    </div>
      <p class="ai-apps-label">Works with the AI apps installed on your computer</p>
      {{AIAPPS}}
    </div>
  </div>
</section>

<section class="section" id="devices">
  <div class="wrap">
    <div class="section-head center">
      <span class="eyebrow">Cross-platform, cross-device</span>
      <h2 class="h2">Any device to any device.</h2>
      <p class="lede">Each platform gets its own app on the same Rust core. Keep every history separate by default, send selected items, or choose full-history sync when you want copies to appear across paired devices.</p>
    </div>
    <div class="flows">
      <div class="flow">
        <div class="flow-track" aria-hidden="true">
          <span class="device"><span class="dev-ico">{{i:windows}}</span>Windows</span>
          <span class="wire"><span class="lock">{{i:lock}}</span><span class="packet k-text">{{i:text}}</span></span>
          <span class="device"><span class="dev-ico">{{i:android}}</span>Android</span>
        </div>
        <h3>Choose what reaches your phone</h3>
        <p>In v0.2.0, pair once, select a text clip or link on Windows, and send it to Android. Existing desktop history stays on the PC.</p>
        <span class="chip chip-accent">New in v0.2.0</span>
      </div>
      <div class="flow">
        <div class="flow-track" aria-hidden="true">
          <span class="device"><span class="dev-ico">{{i:android}}</span>Android</span>
          <span class="wire"><span class="lock">{{i:lock}}</span><span class="packet k-image" style="animation-delay:-1.1s">{{i:image}}</span></span>
          <span class="device"><span class="dev-ico">{{i:apple}}</span>macOS</span>
        </div>
        <h3>An image from your phone on your Mac</h3>
        <p>Screenshots and photos sync as full images (thumbnails first), so they're there when you sit down at your computer.</p>
        <span class="chip chip-warn">macOS experimental</span>
      </div>
      <div class="flow">
        <div class="flow-track" aria-hidden="true">
          <span class="device"><span class="dev-ico">{{i:linux}}</span>Linux</span>
          <span class="wire"><span class="lock">{{i:lock}}</span><span class="packet k-code" style="animation-delay:-2.2s">{{i:code}}</span></span>
          <span class="device"><span class="dev-ico">{{i:windows}}</span>Windows</span>
        </div>
        <h3>Code from Linux, pasted on Windows</h3>
        <p>That command from your Linux box is one hotkey away on your Windows laptop, still tagged with its language.</p>
        <span class="chip chip-ok">Works today on your local network</span>
      </div>
    </div>

    <div class="split" style="margin-top:88px">
      <div>
        <span class="eyebrow">Sync</span>
        <h3 class="h2" style="font-size:clamp(26px,3.2vw,36px)">One scan to pair. Encrypted before it leaves.</h3>
        <ul class="checklist" style="margin-top:20px">
          <li>""" + CHECK + r"""<span><b>QR pairing with a check code.</b> Your computer shows a one-time code valid for 10 minutes; both devices then show the same 4-digit check code.</span></li>
          <li>""" + CHECK + r"""<span><b>End-to-end encrypted.</b> Every clip is sealed with XChaCha20-Poly1305 on the device that copied it. Keys live in the OS keychain.</span></li>
          <li>""" + CHECK + r"""<span><b>On your network, no cloud.</b> A desktop acts as the hub on your Wi-Fi. No account, no server of ours, nothing leaves your home or office.</span></li>
          <li>""" + CHECK + r"""<span><b>Secrets stay put.</b> Sensitive clips are never synced. Synced clips land in history, never silently on your clipboard.</span></li>
          <li>""" + TODO + r"""<span><b>Same network for now.</b> Both devices need to be on the same Wi-Fi or LAN while they sync; changes made while apart catch up when they meet again.</span></li>
        </ul>
        <p style="margin-top:20px"><a class="btn" href="{{R}}docs/sync.html">{{i:book}}Sync guide</a></p>
      </div>
      <div class="window">""" + shot("pairing", "Settings, Devices section: sync is on and ready on port 47821, with a pairing QR code that expires in 9:57 and a Copy link button.", w=1200, h=719) + r"""</div>
    </div>

    <h3 class="h3" style="margin:88px 0 16px">Platform support</h3>
    <div class="table-wrap">
      <table class="matrix">
        <thead><tr><th scope="col">Platform</th><th scope="col">Status</th><th scope="col">Capture</th><th scope="col">Paste-back</th><th scope="col">Sync</th></tr></thead>
        <tbody>
          <tr><th scope="row">Windows 10 / 11</th><td><span class="status-dot ok"></span>Supported</td><td>Automatic</td><td>Yes</td><td>Hub or client</td></tr>
          <tr><th scope="row">Linux</th><td><span class="status-dot ok"></span>Supported</td><td>X11; Wayland with data-control (KDE, Sway, Hyprland). GNOME Wayland only sees X11 apps.</td><td>X11 only</td><td>Hub or client</td></tr>
          <tr><th scope="row">Android</th><td><span class="status-dot"></span>Available (APK)</td><td>One tap: tile, icon shortcut, widget or share menu</td><td>Tap to copy</td><td>Client</td></tr>
          <tr><th scope="row">macOS</th><td><span class="status-dot exp"></span>Experimental</td><td>Capture works (text, rich text, images, file URLs); tested on Apple silicon</td><td>Needs Accessibility permission; untested</td><td>Hub or client (untested)</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</section>

<section class="section section-alt">
  <div class="wrap">
    <div class="section-head">
      <span class="eyebrow">Why another clipboard app</span>
      <h2 class="h2">History tools don't sync. Sync tools don't remember.</h2>
      <p class="lede">{{B}} is built to do both, on the mix of devices people actually own. Here's an honest comparison, including what isn't there yet.</p>
    </div>
    <div class="table-wrap">
      <table class="compare">
        <thead><tr><th scope="col"><span class="sr-only">Feature</span></th><th scope="col">Built-in history<br><span class="m">Win+V and similar</span></th><th scope="col">History apps<br><span class="m">one device</span></th><th scope="col">Clipboard sync<br><span class="m">phone links, bridges</span></th><th scope="col" class="us">{{B}}</th></tr></thead>
        <tbody>
          <tr><th scope="row">Keeps everything, searchable</th><td class="n">—</td><td class="y">✓</td><td class="n">—</td><td class="us y">✓</td></tr>
          <tr><th scope="row">Sorted by type automatically</th><td class="n">—</td><td class="m">some</td><td class="n">—</td><td class="us y">✓</td></tr>
          <tr><th scope="row">Timeline and calendar heatmap</th><td class="n">—</td><td class="m">rare</td><td class="n">—</td><td class="us y">✓</td></tr>
          <tr><th scope="row">Smart paste actions</th><td class="n">—</td><td class="m">some</td><td class="n">—</td><td class="us y">✓</td></tr>
          <tr><th scope="row">Laptop ↔ phone</th><td class="m">with an account</td><td class="n">—</td><td class="y">✓</td><td class="us y">✓</td></tr>
          <tr><th scope="row">Windows + Linux + Android</th><td class="n">—</td><td class="m">some</td><td class="m">some</td><td class="us y">✓</td></tr>
          <tr><th scope="row">End-to-end encrypted, open source</th><td class="n">—</td><td class="m">some</td><td class="m">some</td><td class="us y">✓</td></tr>
          <tr><th scope="row">No account needed</th><td class="y">✓</td><td class="y">✓</td><td class="m">some</td><td class="us y">✓</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</section>

<section class="section" id="privacy">
  <div class="wrap split">
    <div>
      <span class="eyebrow">Privacy</span>
      <h2 class="h2">Your clipboard is yours.</h2>
      <p class="lede" style="margin-bottom:24px">A clipboard manager sees passwords, private messages and keys. {{B}} is designed so that nobody else does.</p>
      <ul class="checklist">
        <li>""" + CHECK + r"""<span><b>Local-first.</b> Your history is a folder on your device. Every app works fully offline and alone.</span></li>
        <li>""" + CHECK + r"""<span><b>No telemetry, no analytics, no account.</b> Nothing phones home. Read every line on GitHub.</span></li>
        <li>""" + CHECK + r"""<span><b>Encrypted sync.</b> Only ciphertext crosses the network, and only to devices you paired.</span></li>
        <li>""" + CHECK + r"""<span><b>Password managers excluded</b> by default, plus any app you add.</span></li>
        <li>""" + TODO + r"""<span><b>On the roadmap:</b> encrypting the on-device database at rest. Today it's protected by your OS account, like your browser history.</span></li>
      </ul>
      <p style="margin-top:20px"><a class="btn" href="{{R}}docs/privacy-security.html">{{i:shield}}Privacy &amp; security in detail</a></p>
    </div>
    <div class="cipher-card" role="img" aria-label="Example of a sync envelope as it travels: only an event id, sender id, timestamp, nonce and ciphertext are visible.">
      <div class="head">{{i:lock}}What the network sees</div>
      <div class="row"><span class="lbl">event_id</span><span class="val">01JBX4Q8M7T2ZK9R3D5F6H0WNC</span></div>
      <div class="row"><span class="lbl">device_id</span><span class="val">01JB7Y2C4E8G6K1M3P5R7T9VXZ</span></div>
      <div class="row"><span class="lbl">ts</span><span class="val">1761998112404</span></div>
      <div class="row"><span class="lbl">nonce</span><span class="val enc">p3Xq9vRk2LmT8wYz1aBc4dEf6gHi7jKl</span></div>
      <div class="row"><span class="lbl">ct</span><span class="val enc">tK8vQ2mZ7nR4xW1pL9sY3cJ6hF0dG5bA2eU8iO4qT7wN1mV3kX6zS9rP2yL5…</span></div>
      <div class="row"><span class="lbl">your clip</span><span class="val">never visible in transit</span></div>
    </div>
  </div>
</section>

<section class="section section-alt">
  <div class="wrap-narrow">
    <div class="section-head center">
      <span class="eyebrow">FAQ</span>
      <h2 class="h2">Questions, answered.</h2>
    </div>
    <div class="faq">
      <details><summary>Is {{B}} free?</summary><div class="a"><p>Yes. It's open source under the MIT license, with no account and no paid tier.</p></div></details>
      <details><summary>Does my clipboard leave my computer?</summary><div class="a"><p>Only if you pair another device, and then only as ciphertext to that device over your local network. There is no {{B}} server and no telemetry.</p></div></details>
      <details><summary>Is there an Android app?</summary><div class="a"><p>Yes. Save the current clipboard with a Quick Settings tile or use Share → ClipTrail. In full-history sync, eligible copies from the computer appear automatically; in the separate-send mode, only items you choose are sent. The APK is sideloaded, not on the Play Store. See <a href="{{R}}docs/android.html">Android setup</a>.</p></div></details>
      <details><summary>Will pairing send my old clips?</summary><div class="a"><p>No. <strong>Send to my phone</strong> creates a separate empty history. Only a text clip or link you select and send reaches the phone. Full-history sync is a separate setting that asks you to confirm sharing eligible history.</p></div></details>
      <details><summary>Can ClipTrail work when my phone is the hotspot?</summary><div class="a"><p>Yes. When Windows asks the first time you pair, approve ClipTrail's local-network firewall permission. It is limited to ClipTrail and local devices, works when Windows labels the hotspot Public, and does not require changing the Wi-Fi profile.</p></div></details>
      <details><summary>Do I need two devices?</summary><div class="a"><p>No. Every app is fully useful on one device: history, search, the picker and smart actions all work offline. Pairing only adds devices when you have them.</p></div></details>
      <details><summary>Is it safe to copy passwords?</summary><div class="a"><p>Copies from password managers are ignored by default. Anything that looks like a one-time code, API key, private key or card number is masked, never searchable, never synced, and deleted after an hour (you can change that).</p></div></details>
    </div>
    <p class="center" style="margin-top:28px"><a class="btn btn-ghost" href="{{R}}docs/faq.html">All questions {{i:arrow}}</a></p>
  </div>
</section>

<section class="final">
  <div class="wrap">
    <span class="logo-big">{{LOGO}}</span>
    <h2 class="h2">Start keeping your trail.</h2>
    <p class="lede">Free, open source, and private by design. Download it, or watch the repo to hear about new releases.</p>
    <div class="hero-cta">
      <a class="btn btn-primary btn-lg" href="{{R}}download.html" data-os-cta>{{i:download}}<span data-os-cta-label>Download {{B}}</span></a>
      <a class="btn btn-lg" href="{{REPO}}">{{i:star}}Star on GitHub</a>
    </div>
  </div>
</section>
"""

# ------------------------------------------------------------------ download
def slot(asset, label, primary=False, soon=None, missing=None):
    attrs = f'data-asset="{asset}" data-label="{label}"'
    if primary: attrs += " data-primary"
    if soon: attrs += f' data-soon="{soon}"'
    if missing: attrs += f' data-missing="{missing}"'
    return (f'<div class="asset skeleton" {attrs}><span class="a-main"><span class="a-name">{label}</span>'
            f'<span class="a-meta">Checking GitHub…</span></span></div>')

DOWNLOAD = r"""
<section class="page-head hero" style="padding-bottom:24px">
  <div class="wrap">
    <span class="eyebrow">Download</span>
    <h1 class="h1" style="font-size:clamp(36px,5vw,56px);margin-top:12px">Get {{B}}</h1>
    <p class="lede">Free and open source. Pick your platform below; the one you're on is highlighted. Builds are pre-release and not code-signed yet, so read the install notes for your system.</p>
  </div>
</section>

<section style="padding:8px 0 72px">
  <div class="wrap">
    <div class="dl-status" id="dl-status" aria-live="polite" aria-busy="true">
      <span class="ico">{{i:tag}}</span>
      <div class="txt"><b>Checking for the latest release…</b><span>Asking GitHub which version is newest.</span></div>
    </div>
    <noscript><div class="dl-status warn"><span class="ico">{{i:info}}</span><div class="txt"><b>JavaScript is off</b><span>Open the <a href="{{REPO}}/releases">Releases page on GitHub</a> to download.</span></div></div></noscript>

    <div class="os-grid">
      <article class="os-card" data-os="windows" id="windows">
        <span class="chip chip-accent detected-tag">Your system</span>
        <div class="os-head"><span class="os-logo">{{i:windows}}</span><div><h2>Windows</h2><span class="os-sub">Windows 10 and 11 · x64</span></div></div>
        <p>Installs for your user only, no admin rights needed. Runs in the background and can start with Windows; the picker opens with <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Space</kbd>.</p>
        <div class="assets">""" + slot("win-exe", "Installer (.exe)", primary=True) + slot("win-msi", "MSI package (.msi)") + r"""<span class="assets-label">{{i:terminal}}Command line</span>""" + slot("cli-win", "clipd CLI (.zip)") + r"""<span class="assets-label">{{i:terminal}}Or install in PowerShell</span><pre class="oneliner"><code>irm https://abhijitdalal26.github.io/cliptrail/install.ps1 | iex</code></pre></div>
      </article>
      <article class="os-card" data-os="linux" id="linux">
        <span class="chip chip-accent detected-tag">Your system</span>
        <div class="os-head"><span class="os-logo">{{i:linux}}</span><div><h2>Linux <span class="chip chip-ok">Supported</span></h2><span class="os-sub">x86_64 · Debian/Ubuntu or any distro</span></div></div>
        <p>Use the <code>.deb</code> on Debian, Ubuntu and derivatives; the AppImage runs almost anywhere. Paste-back works on X11 only.</p>
        <div class="assets">""" + slot("linux-deb", "Debian / Ubuntu (.deb)", primary=True) + slot("linux-appimage", "AppImage") + r"""<span class="assets-label">{{i:terminal}}Command line</span>""" + slot("cli-linux", "clipd CLI (.tar.gz)") + r"""<span class="assets-label">{{i:terminal}}Or install in a terminal</span><pre class="oneliner"><code>curl -fsSL https://abhijitdalal26.github.io/cliptrail/install.sh | sh</code></pre></div>
      </article>
      <article class="os-card" data-os="macos" id="macos">
        <span class="chip chip-accent detected-tag">Your system</span>
        <div class="os-head"><span class="os-logo">{{i:apple}}</span><div><h2>macOS <span class="chip chip-warn">Experimental</span></h2><span class="os-sub">Universal (Apple silicon and Intel)</span></div></div>
        <p>Built by CI and not yet tested on real hardware: clipboard capture works, paste-back needs <strong>Accessibility</strong> permission. A menu-bar app; <kbd>Cmd</kbd> <kbd>Shift</kbd> <kbd>Space</kbd> opens the picker.</p>
        <div class="assets">""" + slot("mac-dmg", "Disk image (.dmg)", soon="Not in this release") + r"""<span class="assets-label">{{i:terminal}}Command line</span><a class="asset" href="{{R}}docs/cli.html">{{i:package}}<span class="a-main"><span class="a-name">clipd CLI</span><span class="a-meta">Install with Cargo (no prebuilt binary yet)</span></span></a></div>
      </article>
      <article class="os-card" data-os="android" id="android">
        <span class="chip chip-accent detected-tag">Your system</span>
        <div class="os-head"><span class="os-logo">{{i:android}}</span><div><h2>Android <span class="chip chip-ok">New</span></h2><span class="os-sub">Sideloaded APK · Android 10+</span></div></div>
        <p>Save copies with one tap from a Quick Settings tile, an app icon shortcut, a widget or the share menu. Pairs with your computer by QR. Not on the Play Store: install the APK directly (Android asks you to allow installs from your browser).</p>
        <div class="assets">""" + slot("android-apk", "Android app (.apk)", primary=True, missing="Not in this release") + r"""<a class="asset" href="{{R}}docs/android.html">{{i:book}}<span class="a-main"><span class="a-name">Android setup guide</span><span class="a-meta">Samsung and other phones, step by step</span></span></a></div>
      </article>
    </div>
  </div>
</section>

<section class="section-tight" id="install-notes">
  <div class="wrap">
    <div class="section-head" style="margin-bottom:32px">
      <span class="eyebrow">Install notes</span>
      <h2 class="h2" style="font-size:clamp(26px,3.4vw,38px)">Before you install</h2>
      <p class="lede">Pre-release builds aren't code-signed yet, so your OS will ask you to confirm. Here's what to expect.</p>
    </div>
    <div class="notes">
      <div class="note-card">
        <h3>{{i:windows}}Windows: SmartScreen</h3>
        <p>Because the installer isn't signed yet, Windows shows <strong>"Windows protected your PC"</strong>.</p>
        <p>{{B}} has applied to <a href="https://signpath.org">SignPath Foundation</a> for free code signing. Once approved, Windows installers will be signed by SignPath Foundation (<a href="{{R}}code-signing.html">code signing policy</a>).</p>
        <ol>
          <li>Click <strong>More info</strong>.</li>
          <li>Click <strong>Run anyway</strong>.</li>
          <li>The first time you turn on sync, allow {{B}} through the firewall on <strong>Private networks</strong>.</li>
        </ol>
      </div>
      <div class="note-card">
        <h3>{{i:linux}}Linux: .deb or AppImage</h3>
        <ul>
          <li><strong>.deb</strong>: <code>sudo apt install ./{{B}}_*.deb</code> pulls in <code>libxdo3</code> for paste-back.</li>
          <li><strong>AppImage</strong>: <code>chmod +x {{B}}_*.AppImage</code>, then run it.</li>
          <li><strong>Wayland</strong>: capture works on compositors with data-control (KDE Plasma, Sway, Hyprland). GNOME lacks it, so {{B}} only sees copies while an X11 app has focus. Paste-back is X11-only: on Wayland the picker copies and you press <kbd>Ctrl</kbd> <kbd>V</kbd>.</li>
        </ul>
      </div>
      <div class="note-card">
        <h3>{{i:apple}}macOS: Gatekeeper</h3>
        <ol>
          <li>Open the <code>.dmg</code> and drag {{B}} to Applications.</li>
          <li>On first launch macOS blocks the app because it isn't notarized by Apple. Open <strong>System Settings → Privacy &amp; Security</strong> and click <strong>Open Anyway</strong> (on macOS 14 and earlier you can also right-click {{B}} in Applications and choose <strong>Open</strong>).</li>
          <li>If macOS says the app "is damaged and can't be opened", clear the download quarantine flag: <code>xattr -dr com.apple.quarantine /Applications/{{B}}.app</code></li>
          <li>For paste-back, allow {{B}} under <strong>Privacy &amp; Security → Accessibility</strong> (Settings in the app links straight there).</li>
        </ol>
      </div>
      <div class="note-card">
        <h3>{{i:android}}Android: sideloading</h3>
        <p>Download the APK on your phone and open it (allow "Install unknown apps" for your browser or file manager when asked), then add the Save clipboard tile, icon shortcut or widget. Samsung needs a few extra steps for background sync.</p>
        <p style="margin:0"><a href="{{R}}docs/android.html">Android setup guide →</a></p>
      </div>
    </div>

    <h3 class="h3" style="margin:56px 0 14px">System requirements</h3>
    <div class="table-wrap">
      <table class="req-table">
        <tbody>
          <tr><td>Windows</td><td>Windows 10 or 11, 64-bit (x64). Uses the Microsoft Edge WebView2 runtime, which Windows 11 includes; the installer fetches it on older systems.</td></tr>
          <tr><td>Linux</td><td>x86_64 with WebKitGTK 4.1 (Ubuntu 22.04 or newer, Debian 12, Fedora 38+). X11 for paste-back; Wayland capture needs a data-control compositor.</td></tr>
          <tr><td>macOS</td><td>macOS 12 or newer, universal (Apple silicon and Intel). Experimental: clipboard capture tested on Apple silicon (Intel not yet tested on real hardware); paste-back needs Accessibility permission.</td></tr>
          <tr><td>Android</td><td>Android 10 or newer (arm64). Tested on Samsung One UI (Galaxy S23 FE, Android 16).</td></tr>
          <tr><td>Sync</td><td>Devices on the same local network (Wi-Fi or LAN) that can reach the hub on TCP port 47821.</td></tr>
        </tbody>
      </table>
    </div>
    <p class="muted" style="font-size:14px;margin-top:16px">Checksums: the Android APK and the CLI archives come with a <code>.sha256</code> file; the APK is signed with the project's release key. Desktop installers aren't code-signed yet; Windows signing through SignPath Foundation has been applied for. Every release is built by GitHub Actions from the tagged source (<a href="{{REPO}}/blob/main/.github/workflows/release.yml">release workflow</a>).</p>
  </div>
</section>
"""

CHANGELOG = r"""
<section class="page-head">
  <div class="wrap">
    <span class="eyebrow">Changelog</span>
    <h1 class="h1" style="font-size:clamp(36px,5vw,56px);margin-top:12px">What's new</h1>
    <p class="lede">Everything that's landed, newest first. Releases are published on <a href="{{REPO}}/releases">GitHub</a>; the full history is in the <a href="{{REPO}}/commits/main">commit log</a>.</p>
  </div>
</section>
<section style="padding:16px 0 96px">
  <div class="wrap">
    <div class="changelog-entry">
      <div class="changelog-meta"><div class="ver">v0.2.0</div><span class="chip chip-accent">December 2026</span></div>
      <div class="prose">
        <p>Pair an Android phone to receive only the text clips and links you select on Windows. Pairing starts with a separate empty history; existing clips stay on the computer. Full-history sync remains a separate, explicit choice.</p>
        <p>This release also adds a one-time Windows firewall permission scoped to ClipTrail and the local network, including phone hotspots labeled Public. Desktop users can protect their local encryption keys with an optional passphrase.</p>
      </div>
    </div>
    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.9</div>
        <div class="date">2026-11-25</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>Your own collections for clips, a phone that finds your computer again by itself, and an important security fix. Update your computer to this version.</p>

        <div class="cl-group">
          <h3>Collections</h3>
          <ul>
            <li>Make your own <strong>collections</strong> (Work, Recipes, Project X…) with a name, an emoji and a colour, and save any clip to one from the clip panel or by dragging it onto the collection in the sidebar. A clip is in one collection at a time, so saving it elsewhere moves it; every change can be undone.</li>
            <li>Clips in a collection are kept forever, like favorites. Deleting a collection keeps its clips.</li>
            <li>Collections sync between your devices and work on Android too (chips at the top, the folder button on a clip). AI assistants can list them and search inside one.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Sync</h3>
          <ul>
            <li>Your phone finds your computer again on its own after the computer changes network or gets a new address (a different Wi-Fi, a hotspot, a new router lease). Before, it kept trying the old address until you paired again.</li>
            <li>When the phone shows your computer as <strong>Offline</strong>, tap it to reconnect right away instead of waiting for the next retry (also <strong>Reconnect</strong> in Settings).</li>
            <li>Pairing the same phone again (after a reinstall) replaces its old entry instead of listing the phone twice.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Security</h3>
          <ul>
            <li>Fixed a flaw that let a paired device read files on your computer: it could sync a clip naming any file and claim the clip had been copied on your computer, then ask for that file. A clip from another device is now always credited to that device, so only files you really copied on your computer can be fetched.</li>
            <li>A device on your network can no longer stop you pairing by sending lots of pairing attempts: the limit now applies to each address separately.</li>
            <li>Images a paired device uploads before their clip arrives are capped at 512 MB, and leftovers are cleaned up, so a device can't fill your disk.</li>
            <li>Connecting Claude Code from Settings → AI assistants works safely when the app's folder has unusual characters (like <code>&amp;</code>) in its path.</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.8</div>
        <div class="date">2026-11-22</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>Bring a file you copied on your computer to your phone, only when you want it.</p>

        <div class="cl-group">
          <h3>Android</h3>
          <ul>
            <li>New <strong>Import</strong> button on every file you copied on your computer (a PDF, a document, a zip, any type). One tap fetches that one file from your computer, encrypted, and saves it to <strong>Downloads › ClipTrail</strong>; then <strong>Open</strong> and <strong>Share</strong> appear. Opening a clip never imports anything, and files you don't import never leave your computer (64 MB per file at most).</li>
            <li>If your computer is off or the file moved, the clip says so and offers <strong>Try again</strong>.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Security</h3>
          <ul>
            <li>Files your computer hands to a paired device are now limited to files copied on that computer. Before, a paired device could ask it for a file by syncing a clip that named it. Update your computer to this version.</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.7</div>
        <div class="date">2026-11-22</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>Ask your AI assistant to find something you copied, set up in one click.</p>

        <div class="cl-group">
          <h3>Desktop</h3>
          <ul>
            <li>New <strong>Settings → AI assistants</strong>: one switch connects {{B}} to the AI apps on your computer: Claude Desktop, Claude Code, Cursor, VS Code (GitHub Copilot), Windsurf, Codex CLI, Gemini CLI, LM Studio. <strong>Copy config</strong> covers any other MCP app. Settings shows when an assistant last used it, so you know it works.</li>
  <li>Assistants can also read what you just copied, filter by device ("what did I copy on my phone?") and save things into your history; two ready-made prompts: <em>Find something I copied</em> and <em>What did I copy today?</em></li>
            <li>The MCP server is built into the app (<code>cliptrail --mcp</code>): nothing extra to install. It runs only on your computer and {{B}} talks to no cloud; with a local model in LM Studio nothing leaves your machine.</li>
            <li>Connect keeps a backup of each app's settings file and never rewrites a file it can't read cleanly.</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.6</div>
        <div class="date">2026-11-22</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>Copy an image file on your computer and use it on your phone, without filling the phone with copies.</p>

        <div class="cl-group">
          <h3>Android</h3>
          <ul>
            <li>Open an image file you copied on the computer to see a preview; <strong>Copy</strong> puts the image on the phone's clipboard and <strong>Save to phone</strong> adds it to Pictures › ClipTrail. The file is fetched from the computer when you tap (encrypted, paired devices only); only its name syncs by itself.</li>
            <li>Clear messages when the computer isn't reachable, the file was moved or deleted, or the computer runs an older {{B}}.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Desktop</h3>
          <ul>
            <li>Answers your phone's requests for copied files: only files listed in your history, to paired devices, up to 64 MB.</li>
            <li>Image previews now read JPEG, WebP, GIF and BMP as well as PNG.</li>
            <li>"Sync anywhere" (relays) is hidden for now; devices sync on the same network and catch up when they're together again.</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.5</div>
        <div class="date">2026-11-21</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>Copying is quicker on both devices, you can see which device a clip came from, and the phone app tells you when there's a new version.</p>

        <div class="cl-group">
          <h3>Desktop</h3>
          <ul>
            <li>The clip panel puts the title, time and app on top, with favorite and delete. Click the content to copy it (drag to select just part).</li>
            <li><strong>Devices</strong> in the sidebar once you sync: see only this computer's or your phone's clips.</li>
            <li>"All clips" is now the Dashboard: everything you copied, with the count and the time range.</li>
            <li>Copies from apps built on Edge WebView2 (Claude, Teams, Outlook…) are credited to the app instead of "msedgewebview2".</li>
            <li>Start with Windows stays on after you reinstall {{B}}.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Android</h3>
          <ul>
            <li>Tap a clip to copy it; tap <strong>›</strong> or long-press to open it. In an open clip, tap the content to copy.</li>
            <li>Update notices: turn on <em>Settings → Updates</em> and {{B}} tells you when a new version is out, with a Download button.</li>
            <li>Filter by device, and no more "Unknown app": the device is shown when Android doesn't say which app it was.</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.4</div>
        <div class="date">2026-11-21</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>The Android app no longer uses an accessibility service, so Android stops blocking the install. On the desktop, screenshots and copied files point back to the real file, and the timeline is cleaner.</p>

        <div class="cl-group">
          <h3>Android</h3>
          <ul>
            <li>No accessibility service. Some phones (Play Protect in India, for example) blocked installing the APK because of it ("can request sensitive data"). {{B}} now saves a copy when you ask it to.</li>
            <li>New one-tap ways to save: long-press the app icon → <strong>Save clipboard</strong> (drag it to the home screen as its own button), and a <strong>Save clipboard</strong> home screen widget. The Quick Settings tile, Share and the text menu still work.</li>
            <li>The always-on notification is now optional and off by default (<em>Settings → Capture → Save button in notifications</em>).</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Desktop</h3>
          <ul>
            <li>Screenshots that Windows or GNOME also saves to your Screenshots folder (for example <kbd>Win</kbd> <kbd>PrtScn</kbd>) are linked to that file; <strong>Open in folder</strong> shows it.</li>
            <li>Copied image and video files show a preview from where they are; videos play when you hover them.</li>
            <li>Images copied from a web page remember the page: <strong>From</strong> and <strong>Open page</strong>.</li>
            <li><strong>Save as…</strong> for images, with the normal save dialog, instead of dropping a copy in Downloads.</li>
            <li>Drag the categories in the sidebar into your own order.</li>
            <li>The timeline shows just what you copied, with links exactly as copied; app, time and device are in the preview pane.</li>
            <li>Fixed: screenshots copied on Windows were saved shifted 3 pixels sideways.</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.3</div>
        <div class="date">2026-11-14</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>{{B}} now starts with your computer and works quietly in the background, like the clipboard history built into Windows.</p>

        <div class="cl-group">
          <h3>Desktop</h3>
          <ul>
            <li>A welcome screen the first time you open {{B}}: the two shortcuts, and one-click toggles for starting at login and the tray icon.</li>
            <li>New installs start with Windows (or at login on Linux and macOS) by default, so no copy is missed after a restart. Turn it off on the welcome screen, in Settings or in the tray menu. Existing installs keep their choice.</li>
            <li>New setting: <strong>Show tray icon</strong>. Turned off, {{B}} keeps saving; open it with the shortcuts or by launching it again.</li>
            <li><strong>Quit {{B}}</strong> is now in Settings too.</li>
            <li>macOS: opening {{B}} again from Finder or Launchpad shows the dashboard.</li>
          </ul>
        </div>
      </div>
    </div>

    <div class="changelog-entry">
      <div class="changelog-meta">
        <div class="ver">v0.1.2</div>
        <div class="date">2026-11-07</div>
        <span class="chip chip-accent">Alpha</span>
      </div>
      <div class="prose">
        <p>The first alpha: the Windows desktop app and the Android app, on the same core, with end-to-end encrypted sync between them. Also: Linux, an experimental macOS build and the <code>clipd</code> CLI.</p>

        <div class="cl-group">
          <h3>Release fixes</h3>
          <ul>
            <li>macOS: a universal <code>.dmg</code> (Apple silicon and Intel), ad-hoc signed so Gatekeeper offers Open Anyway instead of calling it damaged. The dashboard hotkey is now <kbd>Cmd</kbd> <kbd>Ctrl</kbd> <kbd>H</kbd> (<kbd>Cmd</kbd> <kbd>Option</kbd> <kbd>H</kbd> is the system's Hide Others).</li>
            <li>Windows: the app icon is sharp on the desktop, Start menu and taskbar (the icon file now has every size), and the installer and uninstaller use the {{B}} icon.</li>
            <li>v0.1.0 and v0.1.1 were never published; this is the first public build.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Android app and encryption at rest</h3>
          <ul>
            <li>The Android app: the same history, search and smart actions as the desktop, automatic capture through an accessibility service, a Quick Settings tile, the share menu and the text-selection menu. Pairs with your computer by QR. A signed APK you install yourself (not on the Play Store).</li>
            <li>Your history is encrypted on every device: the databases with ChaCha20-Poly1305 (SQLite3 Multiple Ciphers), copied images and thumbnails with XChaCha20-Poly1305. The key stays in the OS keychain (Windows Credential Manager) or the app's private storage on Android.</li>
            <li>Optional relay for syncing when your devices aren't on the same network ("Sync anywhere" in Settings → Devices); it only ever sees ciphertext.</li>
            <li>Opt-in update check on the desktop app; updates are signed and never installed without asking.</li>
            <li>A cleaner dashboard: Dashboard, All clips, Favorites (star any clip), Recent and Trash in the sidebar; a clip panel with the content on top, details and one-click Copy.</li>
            <li>Trash: deleted clips can be restored for 30 days.</li>
            <li><code>clipd export-image</code> saves an image clip as a PNG.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Encrypted sync and smart actions <a class="commit" href="{{REPO}}/commit/e9c3d7b">e9c3d7b</a></h3>
          <ul>
            <li>The desktop app hosts a sync hub on your local network (HTTP + WebSocket, port 47821). Devices pair by QR code: X25519 key exchange, a one-time secret, a matching 4-digit check code, rate-limited.</li>
            <li>Clip events and images travel in XChaCha20-Poly1305 envelopes. Pins and deletes sync too (last writer wins).</li>
            <li>Sensitive clips are never synced; synced clips never touch your OS clipboard on their own; synced writes never echo back.</li>
            <li>Offline outbox, catch-up and reconnect in the client, built to run on Android as well.</li>
            <li><code>clipd sync host | pair | run | devices | revoke | status | reset</code>.</li>
            <li>Settings → Devices with QR pairing, device list and revoke; sync status in the sidebar.</li>
            <li>Smart actions per kind: clean tracking parameters, Markdown link, URL decode; colour as HEX/RGB/HSL; JSON pretty/minify; Markdown code block; dedent; trim, single line, case changes; phone digits; mailto link.</li>
            <li>Actions with live previews in the dashboard; <kbd>Ctrl</kbd> <kbd>Enter</kbd> action list in the picker; optional automatic link cleaning on capture.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Android capture spike <a class="commit" href="{{REPO}}/commit/02cd71b">02cd71b</a></h3>
          <ul>
            <li>A standalone test app to prove copy capture without a custom keyboard: accessibility-triggered capture with a brief focus grab, Quick Settings tile, share target and text-selection action.</li>
            <li>Measures its own capture rate per signal; no network permission; on-device log encrypted with an Android Keystore key.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>macOS support (experimental)</h3>
          <ul>
            <li>macOS clipboard backend: text, rich text, images and file URLs; honours the opt-out markers password managers set; tags clips with the source app.</li>
            <li>Menu-bar app (no Dock icon): the picker is a non-activating panel, so it never steals focus from the app you paste back into. <kbd>Cmd</kbd> <kbd>Shift</kbd> <kbd>Space</kbd> opens it.</li>
            <li>Paste-back via Accessibility permission, with an in-app explainer that links straight to the setting.</li>
            <li>Universal <code>.dmg</code> from the release pipeline; live pasteboard tests run on a real Mac in CI.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Release pipeline <a class="commit" href="{{REPO}}/commit/47c44bb">47c44bb</a></h3>
          <ul>
            <li>Tagging <code>v*</code> builds Windows (<code>.exe</code>, <code>.msi</code>), Linux (<code>.deb</code>, AppImage), experimental macOS (<code>.dmg</code>) and CLI archives into a draft release.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Desktop app <a class="commit" href="{{REPO}}/commit/02e5754">02e5754</a></h3>
          <ul>
            <li>Dashboard: sidebar with counts per kind and app, search, a day-grouped timeline, calendar heatmap, a preview pane per kind, copy / copy as plain text / pin / delete with undo, light and dark themes.</li>
            <li>Quick picker on <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Space</kbd>: <kbd>Enter</kbd> pastes into the previous app, <kbd>Shift</kbd> <kbd>Enter</kbd> pastes plain text, <kbd>Ctrl</kbd> <kbd>1</kbd>–<kbd>9</kbd> quick-paste.</li>
            <li>Tray menu with recent clips, pause capture, start with Windows and settings.</li>
            <li>Settings: rebindable hotkeys, retention, sensitive-clip lifetime, excluded apps.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Core, capture and CLI <a class="commit" href="{{REPO}}/commit/fbf1b1f">fbf1b1f</a></h3>
          <ul>
            <li><code>clipd-core</code>: SQLite store with FTS5 trigram search and versioned migrations; a local classifier for eight kinds (tested on 145 samples); dedup; password-manager exclusion; masked, expiring secrets; image thumbnails.</li>
            <li>Windows capture: event-driven watcher, rich text, images and files, honours the "don't record this" clipboard flags password managers set, paste-back.</li>
            <li>Linux capture: X11 and Wayland data-control backends.</li>
            <li><code>clipd</code>: <code>watch</code>, <code>list</code>, <code>search</code>, <code>show</code>, <code>stats</code>, <code>pin</code>, <code>delete</code>, <code>prune</code>, <code>ingest-text</code>.</li>
          </ul>
        </div>

        <div class="cl-group">
          <h3>Coming later</h3>
          <p class="muted">Paste stack, snippets, OCR, history export, package-manager listings and code-signed installers. See the <a href="{{REPO}}/blob/main/ROADMAP.md">roadmap</a>.</p>
        </div>
      </div>
    </div>
  </div>
</section>
"""

PRIVACY = r"""
<section class="legal">
  <div class="wrap">
    <article class="prose">
      <span class="eyebrow">Privacy policy</span>
      <h1>Privacy</h1>
      <p class="updated">Last updated 7 November 2026</p>
      <p class="doc-lede">Short version: the {{B}} app collects nothing, and this website doesn't track you.</p>

      <h2 id="app">The {{B}} app</h2>
      <ul>
        <li><strong>No data collection.</strong> The apps and the <code>clipd</code> CLI have no telemetry, analytics or crash reporting, and they never contact a {{B}} server, because there isn't one.</li>
        <li><strong>Update checks are optional and off until you choose.</strong> On the desktop app, {{B}} can look for a new version, but only if you turn on <em>Check for updates automatically</em> (it asks once, and you can say no) or click <em>Check for updates</em> in Settings. A check is a plain request for a small file on GitHub Releases (<code>github.com</code>), so GitHub sees your IP address like any download; no information about you, your device or your clips is sent. Updates are signed, verified before they run, and never installed without your confirmation. The Android app never checks.</li>
        <li><strong>Your history stays on your devices.</strong> Clips are stored in a data folder on each device (see <a href="docs/data.html">Data, backup &amp; uninstall</a>). You can delete any clip, or the whole folder, at any time.</li>
        <li><strong>Sync is between your own devices.</strong> If you pair devices, clips travel directly between them over your local network, encrypted end to end. Only devices you paired can read them.</li>
        <li><strong>The relay is optional and blind.</strong> If you turn on "Sync anywhere", encrypted clips pass through a relay server you choose so your devices can sync across networks. The relay only ever sees ciphertext and can't read your clips.</li>
        <li><strong>No account.</strong> There is nothing to sign up for and no personal information to give.</li>
        <li><strong>Sensitive clips</strong> (one-time codes, keys, card numbers) are masked, kept out of search and sync, and deleted after a short time. Copies from password managers are not saved at all.</li>
      </ul>
      <p>The Android app reads the clipboard only when you ask it to save (its tile, icon shortcut, widget, notification button, share or text menu, or opening the app). It doesn't use an accessibility service and never reads screen content.</p>

      <h2 id="website">This website</h2>
      <ul>
        <li><strong>No cookies, analytics, trackers, ads or third-party fonts.</strong> Everything is served from GitHub Pages.</li>
        <li><strong>GitHub Pages</strong> hosts the site, so GitHub receives the usual request information (such as your IP address) when you visit. See <a href="https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement">GitHub's privacy statement</a>.</li>
        <li><strong>The Download page</strong> asks the GitHub API (<code>api.github.com</code>) which release is newest, directly from your browser, so it can link the right files. GitHub's privacy statement applies to that request. The answer is cached in your browser's session storage for 15 minutes and discarded when you close the tab.</li>
        <li><strong>Theme choice.</strong> If you switch between light and dark, the choice is saved in your browser's local storage. It never leaves your device.</li>
      </ul>

      <h2 id="contact">Questions</h2>
      <p>Open an issue on <a href="https://github.com/abhijitdalal26/cliptrail/issues">GitHub</a>. For anything security-related, please follow the <a href="security.html">security policy</a> instead.</p>
    </article>
  </div>
</section>
"""

SECURITY = r"""
<section class="legal">
  <div class="wrap">
    <article class="prose">
      <span class="eyebrow">Security</span>
      <h1>Security</h1>
      <p class="doc-lede">A clipboard manager sits in the most sensitive data path on your machine. This is what {{B}} promises today, what it doesn't yet, and how to report a problem.</p>

      <div class="callout warn">{{i:warn}}<div><p><strong>Pre-release software.</strong> {{B}} hasn't had an independent security audit yet.</p></div></div>

      <h2 id="model">The model in brief</h2>
      <div class="table-wrap">
        <table>
          <thead><tr><th scope="col">Where</th><th scope="col">Protection today</th></tr></thead>
          <tbody>
            <tr><td>On your device</td><td>An encrypted SQLite database and encrypted image files in your user's data folder. The key is kept in your OS keychain (or the app's private storage on Android).</td></tr>
            <tr><td>Between devices</td><td>Every clip and image is sealed with XChaCha20-Poly1305 under a key only your paired devices hold. Requests are authenticated with HMAC-SHA256; the device token itself never travels.</td></tr>
            <tr><td>Pairing</td><td>X25519 key agreement over a one-time QR secret (10-minute, single-use, rate-limited) plus a 4-digit check code shown on both devices.</td></tr>
            <tr><td>Keys</td><td>Windows Credential Manager, macOS Keychain; elsewhere (Linux, Android) a file readable only by your user or the app.</td></tr>
            <tr><td>Secrets you copy</td><td>Password-manager copies are skipped. OTPs, API keys, JWTs, private keys and card numbers are masked, not indexed, never synced and deleted after 1 hour by default.</td></tr>
            <tr><td>Logs</td><td>Clip content is never logged or put in error messages; only ids, kinds and sizes.</td></tr>
          </tbody>
        </table>
      </div>
      <p>The full explanation, including what an attacker on your network can and can't see, is in <a href="docs/privacy-security.html">Privacy &amp; security</a>.</p>

      <h2 id="report">Reporting a vulnerability</h2>
      <p>Please <strong>don't open a public issue</strong> for security problems.</p>
      <ul>
        <li>Report privately through <a href="https://github.com/abhijitdalal26/cliptrail/security/advisories/new">GitHub private vulnerability reporting</a>.</li>
        <li>Read the repository's <a href="https://github.com/abhijitdalal26/cliptrail/blob/main/SECURITY.md">SECURITY.md</a> for scope and severity.</li>
        <li>We aim to acknowledge reports within 72 hours.</li>
      </ul>
      <h3 id="critical">Treated as critical</h3>
      <ul>
        <li>Clip content reaching another party in plaintext, or reaching a device that wasn't paired.</li>
        <li>Secrets or clip bodies written to logs.</li>
        <li>Key material leaving the device it belongs to.</li>
        <li>Seeing someone else's history.</li>
      </ul>
    </article>
  </div>
</section>
"""

SIGNING = r"""
<section class="legal">
  <div class="wrap">
    <article class="prose">
      <span class="eyebrow">Code signing policy</span>
      <h1>Code signing policy</h1>
      <p class="updated">Last updated 7 November 2026</p>
      <p class="doc-lede">How {{B}}'s installers are signed, who can sign them, and what the signature promises.</p>

      <div class="callout info">{{i:info}}<div><p><strong>Status:</strong> Windows code signing through SignPath Foundation has been applied for. Until it is approved, Windows installers are unsigned and Windows shows "Windows protected your PC" (click <strong>More info → Run anyway</strong>). This page will say when signed builds start.</p></div></div>

      <h2 id="windows">Windows</h2>
      <p>Free code signing provided by <a href="https://signpath.io">SignPath.io</a>, certificate by <a href="https://signpath.org">SignPath Foundation</a>.</p>
      <ul>
        <li>Only the Windows installers (<code>-setup.exe</code> and <code>.msi</code>) built from this repository's source are signed.</li>
        <li>They are built by GitHub Actions from a tagged commit on <code>main</code>, with the <a href="{{REPO}}/blob/main/.github/workflows/release.yml">release workflow</a>. Nothing is built or signed on a personal machine.</li>
        <li>Every release is approved by hand in SignPath before it is signed.</li>
      </ul>

      <h2 id="team">Team roles</h2>
      <div class="table-wrap">
        <table>
          <thead><tr><th scope="col">Role</th><th scope="col">Who</th><th scope="col">What they do</th></tr></thead>
          <tbody>
            <tr><td>Committers and reviewers</td><td><a href="https://github.com/abhijitdalal26">abhijitdalal26</a> (<a href="{{REPO}}/graphs/contributors">all contributors</a>)</td><td>Changes reach <code>main</code> only through reviewed pull requests that pass CI. Contributions from anyone else are reviewed before they are merged.</td></tr>
            <tr><td>Approvers</td><td><a href="https://github.com/abhijitdalal26">abhijitdalal26</a></td><td>Approves each signing request in SignPath.</td></tr>
          </tbody>
        </table>
      </div>
      <p>Everyone with these roles uses multi-factor authentication on GitHub and SignPath.</p>

      <h2 id="privacy">Privacy</h2>
      <p>This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. Sync between your own devices, the optional relay and the optional update check only run when you turn them on. See the <a href="{{R}}privacy.html">privacy policy</a> for details.</p>

      <h2 id="other">Other platforms</h2>
      <ul>
        <li><strong>Android:</strong> the APK is signed with the project's release key, so updates install over each other.</li>
        <li><strong>macOS:</strong> the app is ad-hoc signed but not notarized yet; see <a href="{{R}}download.html#install-notes">install notes</a>.</li>
        <li><strong>Desktop updates</strong> are additionally signed with the {{B}} updater key and verified before they install.</li>
      </ul>
    </article>
  </div>
</section>
"""

NOTFOUND = r"""
<section class="notfound">
  <div class="wrap">
    <span class="code">404</span>
    <h1 class="h2" style="margin-top:18px">This page isn't on the trail.</h1>
    <p class="lede" style="margin:0 auto 28px">The link may be old, or the page moved when the docs were reorganised.</p>
    <div class="hero-cta" style="margin-top:0">
      <a class="btn btn-primary" href="{{R}}index.html">Go home</a>
      <a class="btn" href="{{R}}docs/index.html">{{i:book}}Docs</a>
      <a class="btn btn-ghost" href="{{R}}download.html">{{i:download}}Download</a>
    </div>
  </div>
</section>
"""

def build(b):
    b.page("index.html", "{{B}}: your clipboard, everywhere, forever",
           "Open-source clipboard history for Windows, Linux and macOS (experimental), and Android: remembers everything you copy, sorts it by type, and syncs end-to-end encrypted between your devices.",
           INDEX, active=None)
    b.page("download.html", "Download",
           "Download {{B}} for Windows, Android, Linux and macOS (experimental), and the clipd command-line tool.",
           DOWNLOAD, active="download", extra_head='\n<script src="assets/download.js" defer></script>')
    b.page("changelog.html", "Changelog", "What's new in {{B}}, release by release.", CHANGELOG, active="changelog")
    b.page("privacy.html", "Privacy policy", "{{B}} collects nothing. No telemetry, no account, and no cookies or analytics on this website.", PRIVACY)
    b.page("security.html", "Security", "{{B}}'s security model and how to report a vulnerability privately.", SECURITY)
    b.page("code-signing.html", "Code signing policy", "How {{B}}'s installers are signed and who approves each signed release.", SIGNING)
    # 404 is served at any depth, so it uses absolute links.
    nf_root = "/cliptrail/"
    doc = b.head("Page not found", "This page doesn't exist.", "404.html", nf_root) + "<body>\n" + b.header(nf_root, None) + \
        f'<main id="main">\n{b.expand(NOTFOUND, nf_root)}\n</main>\n' + b.footer(nf_root) + "</body>\n</html>\n"
    doc = doc.replace('<meta name="viewport"', '<meta name="robots" content="noindex">\n<meta name="viewport"')
    b.write("404.html", doc)
    # robots + sitemap
    pages = ["", "download.html", "changelog.html", "privacy.html", "security.html", "code-signing.html"] + \
            ["docs/" + (f if f != "index.html" else "") for _, items in b.DOCS for f, _, _ in items]
    import datetime
    today = datetime.date.today().isoformat()
    urls = "\n".join(f"  <url><loc>{b.BASE}{p}</loc><lastmod>{today}</lastmod></url>" for p in pages)
    b.write("sitemap.xml", f'<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n{urls}\n</urlset>\n')
    b.write("robots.txt", f"User-agent: *\nAllow: /\n\nSitemap: {b.BASE}sitemap.xml\n")
