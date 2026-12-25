# WebScraper

Reads any public web page in full and gives it to an AI assistant, or to a
person, as clean text in parts. Nothing is cut without saying so.

- `open_page`, `read_more`, `read_section`, `find_in_page`, `get_links` and
  `search_wikipedia` are MCP tools at `POST /mcp`, and routes under `/api/pages`.
- `search_web` searches the web, through a SearXNG of our own.
- `start_crawl`, `start_download`, `save_page` and `start_ai_task` do what takes
  a while: whole sites, files, videos and their words, and an AI model with a
  browser. `get_task` follows them, and `read_file` and `find_in_file` read what
  they leave in Files. `start_crawl` uses Scrapy, or Crawlee with a browser for
  sites that need JavaScript.
- `list_sites`, `save_site` and `reset_site` change how one website is read.
- The Read screen shows what a chat gets from an address. The Browser screen is
  a real browser to use by hand: it can also save the whole page as an image and
  run JavaScript in it. The Tasks screen starts and follows tasks.

`scripts/run.sh` runs it for development. `docker/run.sh` runs it in Docker.
`docker/model-key.sh` sets the key of the AI model that `start_ai_task` uses.
The settings are in `config/config.yaml`, under `reader`, `drivers` and `docker`. The plan is in
`TODO.md`, and the API is in `config/api.md` and `config/mcp.md`.
