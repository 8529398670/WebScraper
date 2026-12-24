# WebScraper

Reads any public web page in full and gives it to an AI assistant, or to a
person, as clean text in parts. Nothing is cut without saying so.

- `open_page`, `read_more`, `read_section`, `find_in_page`, `get_links` and
  `search_wikipedia` are MCP tools at `POST /mcp`, and routes under `/api/pages`.
- `list_sites`, `save_site` and `reset_site` change how one website is read.
- The Read screen shows what a chat gets from an address.

`scripts/run.sh` runs it for development. `docker/run.sh` runs it in Docker.
The settings are in `config/config.yaml`, under `reader`. The plan is in
`TODO.md`, and the API is in `config/api.md` and `config/mcp.md`.
