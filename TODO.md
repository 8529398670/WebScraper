# WebScraper: plan and TODO

A self-hosted server that fetches any page we ask for, cleans it, and hands the
whole thing to an AI assistant in parts it can read. It is mainly for voice
chats: "find the page about X and tell me what it says about Y".

Facts below were checked on 2026-12-24.

## 1. The problem, measured

| English Wikipedia article | Page HTML | Article text (API) | Sections |
|---|---|---|---|
| World War II | 2,091,444 bytes | 82,562 characters | 38 |
| Dog | 1,625,364 bytes | 51,570 characters | 36 |
| Penguin | 692,578 bytes | 30,093 characters | 20 |

- The page is about 25 times bigger than the article. A tool that reads HTML up
  to a size limit can use that limit up on markup.
- Clean text still does not always fit. 82,562 characters is roughly 20,000
  tokens. Claude Code warns about MCP output over 10,000 tokens and has a
  default limit of 25,000.
- The assistant is often not told that anything is missing.
- Wikipedia's plain-text API (`prop=extracts`) drops things without saying so:
  on "Dog" the infobox and the footnotes were gone. It cannot be the only source.
- Each new website can bring another permission prompt.

Not measured: exactly where each assistant's built-in browsing cuts off.

### What fixes it

1. **Never cut silently.** Every answer says how long the page is, which part
   this is, and how to get the next part.
2. **Outline first.** The assistant gets the section list, then asks for the
   section it needs.
3. **Site profiles.** Each site gets its own rules. Wikipedia is the first.
4. **One connector.** All sites go through one server, so there is one thing to
   approve, not one per website.

## 2. Architecture

```
Claude / ChatGPT / browser
        |  MCP or web UI
        v
Rust server (rust-webserver template)
  logins, API keys, MCP tools, site profiles, cache, task list, files
        |  internal Docker network, with no route out of it
        +--> worker   Python: browsers, OCR, crawls, downloads, AI drivers
        +--> search   SearXNG
                |  both reach the internet only through
                +--> gate   a proxy to public addresses, and the AI model,
                            whose key only the gate has
```

- **Rust for the server, Python for the scraping.** Most of the chosen tools are
  Python. PDFTools already runs a server with a separate worker; follow it.
- **Plain page reading is in Rust**, inside the server (`src/reader`). The Python
  workers add what it cannot do.
- **One worker, one process for each read or task**, so a crashed browser stops
  only its own work. Plain fetches are in the server and need no worker.
- **The gate** is separate because the worker opens strangers' pages, and
  browser-use runs Python that a model wrote. Neither may reach the key or a
  private address.
- **Everything runs on `7291HPEliteDesk`** (x86_64, 8 cores, 31 GB memory, 98 GB
  disk free, disk 78% full). The containers have memory and CPU limits.

### The ladder

Start at the cheapest step. Move up only when a check fails: blocked status,
empty page, a "turn on JavaScript" page, or much less text than expected. Save
the step that worked in the site's profile.

| Step | Method | Main tool |
|---|---|---|
| 0 | Official source | API, RSS, sitemap, bulk download, hidden JSON API |
| 1 | Plain HTTP | curl_cffi + selectolax |
| 2 | Light browser | Lightpanda |
| 3 | Full browser | Playwright (Python) |
| 4 | Patched browser | Patchright, Camoucat |
| 5 | Real browser + OS input | Docker + Xvfb + Chrome + xdotool |
| 6 | Read the screen | Scroll and pan the rendered page, screenshot, OCR |
| 7 | AI driver | browser-use, Stagehand, Skyvern |
| 8 | Hand over to a person | noVNC, for logins and CAPTCHAs |

Step 6 is the backup for reading, not for access. It works with whichever browser
from steps 3 to 5 can show the page, and is used when the page is visible but its
text cannot be taken from the HTML.

### MCP tools

Few tools, with short answers, because voice has no screen to scroll.

| Tool | Answers with |
|---|---|
| `search_web` | Titles, addresses and one line each |
| `open_page` | Title, summary fields, outline, total length, first part |
| `read_section` | One section by name or number |
| `read_more` | The next part, from a cursor |
| `find_in_page` | Matching passages with their section names |
| `get_links`, `get_tables` | Links or tables as data |
| `screenshot` | An image of the page |
| `start_crawl`, `start_download`, `save_page`, `start_ai_task` | A task id |
| `get_task`, `list_tasks`, `stop_task` | Progress, then the files or the answer |
| `read_file`, `find_in_file` | A stored text in parts, or the passages with some words |

Every page answer carries:

```json
{
  "url": "", "title": "", "fetched_at": "", "method": "", "from_cache": false,
  "total_chars": 0, "part": 1, "parts": 1, "next_cursor": null,
  "complete": true, "warnings": []
}
```

`complete` is false whenever anything was left out, and `warnings` says what.
The default part size stays under 10,000 tokens and can be changed per API key.

## 3. Phases

Each phase ends with something usable.

### Phase 1: any website, and proof that voice works

`open_page` takes any public address. Wikipedia is only the first site with rules
of its own. Whether voice can use the connector is still the biggest unknown: no
documentation was found that says so for Claude or ChatGPT.

- [x] Scaffold with the `rust-webserver` skill, all features on
- [x] Read any public page over plain HTTP, in Rust: outline, parts, warnings
- [x] `open_page`, `read_more`, `read_section`, `find_in_page`, `get_links`,
      `search_wikipedia`
- [x] Rules per site, changed from a chat with `save_site`
- [x] Read screen, showing what a chat gets
- [x] Run on the EliteDesk, on 127.0.0.1:30619
- [x] Public HTTPS address on the Cloudflare tunnel, set as `server.public_url`.
      The chat tools were tested through it on 2026-12-24
- [ ] Add it to Claude as a custom connector, with the API key as a request header
- [ ] Use a user-role key, so admin tools are not offered in chats
- [ ] **Talk to the agent by voice and have it call these MCP tools.** Write the
      result here
- [ ] Test ChatGPT separately. Custom MCP there depends on plan and platform, and
      the template's MCP endpoint has no OAuth
- [ ] If one agent's voice mode cannot call MCP tools, use an agent whose voice
      mode can. This site gets no voice features of its own
- [ ] Offer fewer tools in a chat: a user key sees 34, and 9 are for reading

Done when: a question about a late section of "World War II" is answered
correctly in a chat, with the section fetched through this server.

First run, 2026-12-24, 30 addresses over plain HTTP:

| Result | Count | Which |
|---|---|---|
| Read with text | 21 | Wikipedia (5), BBC, Guardian, Hacker News, MDN, Python and Rust docs, GitHub, arXiv, a whole novel, RFC 9110 and others |
| Refuses plain HTTP (403) | 4 | New York Times, AP, Stack Overflow, Allrecipes |
| Empty without JavaScript | 2 | Reddit, old Reddit |
| Not supported yet | 1 | PDF |
| Not a page | 2 | An Amazon address that answered 404, a test address that always answers 503 |

On Dog, Penguin and World War II, every paragraph over 60 characters in
Wikipedia's own text was found word for word in ours.

### The climb (built 2026-12-24)

`open_page` begins with the simplest method and goes up until one gives the page.
How each method did is remembered for the site: how often it worked and how long it
took. The next page begins with the best one, and the ladder is tried from the bottom
again every 14 days. A page nothing could read teaches nothing. A request or a site's rules
can name any method, which turns the climb off.

| Step | Method | Status |
|---|---|---|
| 0 | Site's own data: MediaWiki API, RSS and Atom, sitemap, JSON-LD article, PDF text | Built |
| 1 | `html`: plain request, in Rust | Built |
| 2 | `curl_cffi`: a browser's network fingerprint | Built |
| 3 | `lightpanda`: runs JavaScript, does not scroll | Built |
| 4 | `playwright`: Chromium, scrolled to the end | Built |
| 5 | `patchright`, then `camoucat` | Built |
| 6 | `desktop`: real Chrome, Xvfb, openbox, xdotool | Built |
| 7 | `ocr`: scroll, pan, screenshots, Tesseract | Built |
| Options | `playwright_firefox`, `playwright_webkit`, `nodriver`, `zendriver`, `puppeteer`, `seleniumbase` | Built |
| By hand | `live`: the Browser screen, and `open_browser`, `use_browser`, `close_browser` for an agent | Built |

- `scripts/worker_test.sh` reads our own test site (`worker/tests/site.py`) with every
  method: JavaScript, lazy loading, web components, a canvas, a wide table, a site
  that refuses plain readers, and a redirect to a private address.
- A CAPTCHA stops the climb. A person answers it on the Browser screen, and the
  page is then read with `live`.
- Not known yet: how far the climb gets on the four sites that answered 403. It has
  only been run on our own pages and on sites made for practice.

### Phase 2: Wikipedia done properly

- [x] Find pages through the MediaWiki search API
- [x] Get sections and HTML from the MediaWiki API, then clean the HTML ourselves
- [ ] Keep infobox, tables, lists, image captions and footnotes, each switchable
- [ ] Handle redirects, disambiguation pages and other languages
- [ ] Send a descriptive User-Agent with a contact address chosen in the config;
      obey rate limits and `Retry-After`
- [x] Add `read_section`, `read_more`, `find_in_page`
- [x] Completeness check on every read: a section in the API's list that is not in
      our output becomes a warning

Done when: the three articles in section 1 can be read to the end, with no
section missing.

### Phase 3: any ordinary website

- [x] curl_cffi
- [ ] Compare it with wreq, which is Rust
- [x] Fetch worker with a queue, time limits and a health check
- [x] RSS, Atom, sitemap (`list_site_pages`) and JSON-LD articles
- [ ] Other embedded JSON, such as `__NEXT_DATA__`
- [ ] curl_cffi fetches, selectolax parses, trafilatura extracts article text
- [ ] Fall back to a second extractor when the first returns too little
- [ ] Convert to Markdown with the outline kept
- [x] PDFs and plain text
- [ ] Word files, and PDFs that are only pictures
- [x] `search_web` using self-hosted SearXNG
- [ ] Cache with a lifetime per site; keep old copies to compare
- [ ] Follow "next page" links and join multi-page articles

### Phase 4: site profiles

Kept in the database and changed with `save_site`. What is not set follows the
defaults, and a site's rules cover its subdomains:

```yaml
site: wikipedia.org
method: mediawiki              # auto climbs; any method in the table above
content: []                    # CSS for the part to read; empty finds it
keep: []                       # CSS for things normally left out
drop: [ .navbox , .ambox ]     # CSS for things to leave out
images: true
links: false
part_tokens: 6000
cache_minutes: 60
```

- [x] Profile format, validation and defaults
- [ ] Editor with a live preview: raw page beside cleaned page
- [ ] Saved sample pages per profile, so a site redesign shows up as a failing test
- [ ] "This page came out wrong" button and MCP tool, which queue a profile fix
- [ ] Write profiles for the ten sites used most (list to be filled in)

### Phase 5: pages that need JavaScript

- [ ] Try playwright-rust and Python Playwright on the same pages, then pick the
      default. The other stays as an option
- [x] Browser worker with Playwright and Chromium
- [x] Wait for content, scroll lazy pages
- [ ] Open "read more" blocks
- [ ] Record network requests to find a site's hidden JSON API, then use step 0
- [x] Saving a page to one file with SingleFile (`save_page`)
- [ ] Screenshots as a tool of their own
- [x] Lightpanda as the cheaper step before Chromium
- [ ] Saved logins, encrypted, one browser profile per site

### Phase 6: backup reader (render, scroll, pan, OCR)

For sites whose HTML is useless: text drawn on a canvas or as images, scrambled
text, or lists that delete rows as they scroll away. If a person can see it, this
should be able to read it.

- [ ] Before OCR, try the browser's own text: the accessibility tree, then print
      to PDF and read its text layer. Both are faster and more exact
- [x] **Auto-scroller**: one screen at a time with an overlap, wait for the page to
      settle, stop when nothing new appears or a limit is reached
- [x] **Auto-panner**: move sideways across wide tables, maps and canvases, row by
      row, so the whole area is covered as a grid of tiles
- [x] Scroll boxes inside the page as well as the page itself
- [x] Hide sticky headers and fixed bars after the first tile
- [ ] Close pop-ups that cover text in the first tile
- [x] Take screenshots at 2x scale, for small text
- [ ] OCR with position and confidence for each line. Compare Tesseract and
      PaddleOCR on the same saved tiles, then choose one
- [x] Join tiles by the page's scroll position, and by repeated lines on a canvas
- [ ] Keep the cells of a table together
- [ ] Send only low-confidence tiles to an AI vision model
- [x] Return the same outline, parts and cursor as any other page, with
      `method: "ocr"` and a warning where confidence is low
- [ ] Keep the tiles, so a doubtful passage can be checked against the image
- [x] Carry on after 45 seconds, and answer `still_reading` until it is done
- [x] Let a profile force it (`method: ocr`), and add an `ocr` option to `open_page`

Done when: a Wikipedia article read only by OCR matches the text from Phase 2
closely (target: 98% of words, in the right order), and a canvas page and a
sideways-scrolling table are read to the end.

### Phase 7: difficult sites

- [x] Patchright, then Camoucat, as step 4
- [x] Docker + Xvfb + openbox + Chrome as step 5
- [x] Playwright reads and waits; xdotool scrolls, and clicks in the live browser
- [x] Watch live and take over on the Browser screen, only behind the server's login.
      It sends pictures, so it needs no second port
- [ ] x11vnc + noVNC as a smoother option. Both are in the image, not connected
- [x] Stop at a CAPTCHA or login page and ask a person

### Phase 8: crawls, downloads and media

Built 2026-12-24. Each is a task: it goes on by itself, `get_task` says how far it
is, and what it makes is kept in Files, encrypted. The Tasks screen does the same
by hand. The task list is in memory, so a restart forgets it; the files stay.

- [x] Scrapy for whole sites (`start_crawl`): the pages as one text file, which
      `find_in_file` and `read_file` read. It obeys robots.txt
- [x] Crawlee (Python) for sites that need JavaScript (`start_crawl` with `crawler: crawlee`):
      each page is opened in Chromium. It obeys robots.txt too
- [ ] scrapy-playwright, for crawling pages that need JavaScript
- [x] wget2 copies (`start_crawl` with `copy`), aria2 downloads (`start_download`)
      Copies only work for sites on ports 80 and 443: this wget2 drops any other
      port when it goes through a proxy
- [x] yt-dlp for video, audio and subtitles, so a video can be read as text
- [ ] Words of a video that has no subtitles, with Whisper
- [ ] Watch a page and report changes
- [ ] Export as Markdown, JSON, CSV or WARC

### Phase 9: AI drivers

- [x] The agent drives the live browser itself, with this app's own MCP tools
- [x] Playwright MCP is not needed: `open_browser`, `use_browser` and `close_browser`
      do the same
- [x] browser-use, Stagehand and Skyvern (`start_ai_task`), with a limit on steps
      and on model requests in an hour. They need a key for a model:
      `docker/model-key.sh`
- [ ] Compare the three on the same three tasks with a real model. So far they have
      only run against a stand-in (`worker/tests/model.py`)
- [ ] agent-browser and Playwright CLI as options
- [x] The drivers are told never to submit, buy, send or sign in. It is an
      instruction to the model, not a lock

## 4. Every tool, and where it goes

**Rule: nothing is dropped.** Every tool here stays available as an option. Core
only means built and tried first.

**Core**: built in first. **Option**: a switchable engine, chosen per site profile
or per request. **Dev**: used while building. **Elsewhere**: cannot run in the
Linux container, so as an option it needs a helper on a macOS, Windows or Wayland
machine.

| Group | Core | Option | Dev or elsewhere |
|---|---|---|---|
| 0. No scraping | Official API, RSS (feedparser), sitemap, JSON-LD, hidden JSON API | Bulk download (Wikipedia dumps, Kiwix) | Dev: DevTools, mitmproxy |
| 1. Download | wget2, aria2, yt-dlp, SingleFile | wget | Dev: curl |
| 2. HTTP, Python | curl_cffi, httpx (plain APIs) | niquests, aiohttp, wreq/rnet, requests | |
| 2. HTTP, Node | | fetch, got, impers | |
| 3. Parser, Python | selectolax, trafilatura | lxml, parsel (comes with Scrapy), BeautifulSoup | |
| 3. Parser, Node | | cheerio | |
| 4. Crawl | Scrapy, scrapy-playwright | Crawlee (Python, Node), Scrapling, Crawl4AI, Colly | |
| 5. Light browser | | Lightpanda | |
| 6. Full browser | Playwright (Python, Chromium) | playwright-rust, Playwright Firefox and WebKit, Puppeteer, Selenium | Elsewhere: real Safari (macOS) |
| 7. Patched browser | Patchright | Camoucat, nodriver, zendriver, SeleniumBase | |
| 8. Display | Xvfb, openbox | TigerVNC (Xvnc) | |
| 8. Input | xdotool | PyAutoGUI | Elsewhere: ydotool (Wayland), AutoHotkey v2, pywinauto (Windows), Hammerspoon, cliclick (macOS) |
| 8. Watch live | x11vnc, noVNC | | |
| 8. Find target | Browser element position | OpenCV, OCR, AI vision | |
| 8. Isolation | Docker | VM | |
| Backup reader | Auto-scroller and panner (ours), one OCR engine: Tesseract or PaddleOCR | AI vision for low-confidence tiles | |
| 9. AI driver | Our own live-browser tools | browser-use, Stagehand, Skyvern, Playwright CLI, agent-browser | Dev: Chrome DevTools MCP. Elsewhere: Opensky (full desktop) |

Added to the original list:

| Tool | Why |
|---|---|
| SearXNG | Self-hosted web search. Without it, only known addresses can be opened |
| Readability, Defuddle | Second opinion when trafilatura returns too little |
| MarkItDown, Docling | PDFs and Office files to Markdown |
| scrapy-playwright | Lets Scrapy crawl JavaScript pages |
| warcio, Browsertrix Crawler | Standard web archive files |
| changedetection.io | Reference for watching pages |
| Firecrawl, Jina Reader | Self-hostable page-to-Markdown services; compare our output with theirs |
| Wayback Machine | Pages that are gone or down |

Notes from checking the list:

- **Camoufox is now Camoucat.** The repository moved to `daijro/camoucat`, and the
  `camoufox` PyPI page names `camoucat` as its replacement.
- The other GitHub projects checked are not archived. x11vnc is the quietest,
  with its last push in May 2025.
- **playwright-rust** (`padamson/playwright-rust`, crate `playwright-rs`) would let
  the Rust server drive a browser without a Python worker. Version 0.22 states full
  Python API parity, is Apache-2.0 and was updated on 2026-12-24. It is pre-1.0,
  has one main author, and still runs Playwright's Node.js server underneath.
  Compare it with Python Playwright at the start of Phase 5.
- Lightpanda, SingleFile CLI, nodriver, zendriver, Skyvern, SearXNG and Firecrawl
  are AGPL-3.0. Check what that requires before sharing the app or its code.

## 5. Safety rules

- [x] **Block private addresses.** Other apps on the EliteDesk listen on
      localhost. Refuse private, loopback and link-local addresses, and check
      again after DNS and after every redirect
- [ ] **Page text is untrusted.** Mark it as page content, never as instructions
- [x] The worker gets no database access and no keys, and has no way out but the gate
- [ ] Per-site rate limits and one shared queue; back off on 429 and 503
- [x] robots.txt is obeyed for crawls. There is no override
- [ ] Limits on page size, time, redirects, downloads and browser memory
- [x] Downloads count against the account's file quota, because the disk is 82% full
- [ ] Saved logins are encrypted and never returned through MCP
- [x] No automatic CAPTCHA solving

## 6. How we know it works

- [ ] A fixed set of about 30 pages: Wikipedia, news, docs, forum, shop, PDF,
      JavaScript app, multi-page article, canvas page, wide table
- [ ] Per page: expected headings, one fact from the last section, minimum length
- [ ] Run against saved copies on every change, and against live sites weekly
- [ ] Track success rate, step used, time and size per site
- [ ] Speed goals: cached under 0.5 s, plain fetch under 3 s, browser under 15 s

## 7. Open questions

- [ ] Can voice mode call the connector? (Phase 1)
- [ ] Which ten sites matter most after Wikipedia?
- [ ] Which sites need a saved login?
