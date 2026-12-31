# Recipes

A recipe tells Happenings how to read one website that has neither a calendar feed nor event data. Recipes are **declarative only** ([ADR 0006](../docs/adr/0006-declarative-recipes-only.md)): no scripts, no code. They come with the program and are used on their own for the addresses they name ([ADR 0040](../docs/adr/0040-recipes-come-first.md)).

For a venue of your own you need not write one: if you have a language model, it proposes a recipe after it has read the page, and you take it over with a click ([ADR 0041](../docs/adr/0041-a-model-proposes-recipes.md)). The recipes here are for everybody.

Each recipe is a folder:

```text
recipes/
└── open-ground-website/
    ├── recipe.toml        the recipe
    ├── test-page.html     a saved copy of the list of events (test-page.ics for a feed)
    ├── test-page-2.html   the first of more_pages, and so on
    ├── expected.json      the events the recipe must extract from it
    ├── test-event.html    with [lineup]: a saved copy of the page of one event
    └── expected-lineup.json
```

## recipe.toml

```toml
[recipe]
id = "hall-website"                     # the name of the folder
version = "1.0.0"
source_url = "https://hall.example/programm"
strategy = "css"                        # "ical" | "jsonld" | "css"
saved = "2026-12-27"                    # when the test page was saved
also_for = ["https://hall.example/en"]  # pages built the same way
instead_of = ["https://hall.example"]   # typed by people, but the programme is at source_url
more_pages = []                         # other parts of the programme, built the same way

# Only for strategy = "css"
[css]
item = "article.event"
title = "h2"
start = "time[datetime]@datetime"
url = "a@href"
artists = ".lineup li"

# Categories of the website and what they mean
[kinds]
Klubnacht = "DanceEvent"

[defaults]
venue = "Hall"
schema_type = "MusicEvent"

# Who plays when, on the pages of single events
[lineup]
pages = "/event/"
group = ".floor"
stage = "h2"
item = "li"
name = "b"
start = "time@datetime"
```

`more_pages` are read together with `source_url`: at most three, on the same host.

`selector@attribute` reads an attribute instead of the text. Selectors look inside of the `item` and at the item itself. A list like `title = ["h2", ".category"]` takes the first one that says something.

| Field in `[css]` | |
| --- | --- |
| `item`, `title`, `start` | Needed. An entry without title or day is left out |
| `time` | The hours, if they are apart from the day |
| `end` | Last day or hour, if it is not next to the start |
| `doors` | When the doors open |
| `url`, `ticket_url` | Links, also relative ones |
| `price`, `description` | As printed. Several descriptions are joined with " · " |
| `artists` | One name for each match. With `artists_separator = ","` a match holds several |
| `venue`, `city` | If they change from event to event |
| `kind` | The category, for `[kinds]`. What is not listed there is guessed from title and category |
| `cancelled` | If this is there, the event is cancelled |

| Field in `[lineup]` | |
| --- | --- |
| `pages`, `item`, `name` | Needed. `pages` is how the path of these pages begins. Of `name` only its own words count, not those of elements inside |
| `group`, `stage` | One floor or stage, and where its name is |
| `label` | What stands behind the name: a label, "live". Several are joined with " · " |
| `start`, `end` | Day and hour together, best an ISO date in an attribute |

With `[lineup]`, the hours and floors of an event need no language model ([ADR 0072](../docs/adr/0072-who-plays-when-and-on-which-floor.md)).

Days and hours are read the way people print them: `Fr 08.01.27 20:00`, `8. Januar, 20 Uhr`, `5.–7.2.2027`, `22:00–06:00`, `Einlass 19:00, Beginn 20:00`, or ISO dates. Without a year, the day is up to three months ago or still to come. Dates with slashes and "January 8" are not understood.

## Writing one

1. Save the page. Cut it down to the list of events, with a few entries of each sort (cancelled, over, with and without tickets). No pictures, no scripts, no texts beyond the list: the repository is public.
2. Write `recipe.toml`.
3. `UPDATE_RECIPES=1 cargo test -p happenings-extract-recipe` writes `expected.json`. Compare it with the website. The test only knows that nothing changed, not that it is right.
4. Without the variable, the same command checks all recipes, as CI does.

## Rules

- Bump `version` whenever selectors change; keep a short note in the pull request.
- Always update `test-page.html`, `saved` and `expected.json` together.
- Respect the site's robots.txt and text-and-data-mining reservations. If a site opts out, do not add a recipe.
