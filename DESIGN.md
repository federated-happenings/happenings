# DESIGN.md

Visual design and UI principles for Happenings. Binding for the web UI and for UI plugins. Styles are in `crates/server/static/happenings.css`, reference markup and the tear interaction in `happenings.js`, movement in `motion.js`. Both work without a frontend framework.

## Idea

happenings is a wall of posters. Events are pasted up, news is pasted over, and you tear off what you want. Every visual rule follows from one of these three things happening to paper. The interface around the posters is quiet: words, black, white, grey.

## Principles

1. **What, then when, then the rest.** The headline is the picture and fills the sheet: the people at concerts and club nights, otherwise the title (see Who comes first). The date is second and always sits at the foot. Time follows the date at about half its size. Category, distance and price are small.
2. **One size for all.** Every sheet on a wall has the same size, so no event shouts over another and the wall always closes without holes. How well something fits you decides the order within a day, not the size. Only where one event is alone on the page, in Discover and on its own page, it hangs as A4, in Discover with one sentence why. The quality of a venue's design decides neither.
3. **Orange is yours.** `tear` appears with your decision: while you tear the Yes stub, on the word *Dabei* at an event, in the stack and in the calendar. Pointing at a stub is not a decision: it fills *Ja*, *Vielleicht* and *Nein* alike with the ink of the poster. Before that every stub is glass in the colour of its poster, so the events stay the loudest thing on the wall.
4. **Paste over, never erase.** A cancelled event or a new date gets a strip in `paste`. The old date stays readable below it. The interface does what the data model does: annotate, never overwrite.
5. **The wall is ours, the posters are theirs.** Venues, organizers and artists bring their own colours, mark and motif. Format, type, the place of the date and the stubs never change. See Guests.
6. **Every poster has an imprint.** Source and age are always one line at the foot of the detail view, in words.

## Colour

- Put everything on `wall`. White `paper` and the stock colours lie on it with a soft shadow, never with an outline.
- A guest's colours replace the paper colour. Everything below is the house poster, for venues without a look of their own.
- The paper colour answers one question: what kind of evening is this? `stock-loud` for listening and dancing (Konzert, Party), `stock-watch` for sitting and watching (Film, Lesung, Ausstellung), `stock-join` for taking part (Treff, Workshop, Markt). A new category joins one of the three. There is no fourth colour.
- Colour never stands alone. Pictogram and word name the category.
- Text on stock colours and on `tear` is always black, in both themes.
- An event without a category is printed on `paper`.
- There is no red for errors and no green for success. Say what happened in words, on `paste` if it is urgent.
- At night (`data-theme="nacht"`) the wall goes dark and the posters stay as bright as under a street lamp. `paper` turns dark grey, stock colours do not change.

## Type

One typeface, Bricolage Grotesque, in two cuts. **Narrow shouts, wide speaks.** `Bricolage Narrow` (width 75, weight 800) sets titles, dates, times and stubs. `Bricolage Text` (width 100, weights 400 to 800) sets everything you read in sentences. Fonts are served by the instance itself, never from a font service.

- Sizes follow the paper: each step is about 1.4 times the one before (12, 16, 23, 32, 45, 64, 90, 128).
- Text size is a personal setting with three steps: `small` is 11, 13 or 15px, body text 14, 15 or 17px (`data-text="s"`, none, `"l"`). Never set these two sizes in pixels, use `--small` and `--body`.
- Use tabular figures for dates and times.
- Write dates as weekday and date: "Sa 26.12." Never only "morgen", because sheets from different weeks hang side by side.
- Do not use italics, all caps or letterspaced labels. Do not join facts with dots or slashes: use commas or separate columns.

### Fitting a title

Titles come from other people's websites, so they can be anything. The server measures each headline in its typeface and sends how wide it is on one line (`--w1`), on two (`--w2`) and so on, up to twelve. The stylesheet knows the free room between head and date and takes the largest size that fits it. A headline never touches the date.

- Words longer than 14 letters may be hyphenated by the browser. Names are never hyphenated.
- A long title gets smaller, never a larger sheet.
- For a run write "bis 14.2." in place of the date and leave out the time.

### Who comes first

Every club has a "Clubnight". What differs are the people, so they are the headline of concerts and parties, one name per line, and the title stands small below them.

- If the title names one of them already ("Lotte Fluss + Band"), it stays the headline. The others follow small: "mit Rasterfeld".
- At a workshop, a reading or a festival the title stays the headline, too.
- Whoever you follow comes first, then the order of the venue.
- A4 shows eight names, A6 three. The rest is a number: "Clubnight, 2 mehr".
- Lists do the same: people, then kind, title and venue.
- On an artist's own page the title leads. Who plays is clear there.

## Shape and space

- **A sheet is one pane of sandblasted, dyed glass** (`radius`, 4px, cut straight), from the top edge to the stubs. Two dyes lie next to its colour, one on each side of the hue circle, at the same lightness. The stubs are cut from the same pane and carry its colour on; they are never white. Matt, without reflections. Where this file says paper, it means the colour and the size of a sheet.
- **The glass is computed, not painted on.** `glass.js` works it out for every pixel on the graphics card (WebGL 2): absorption by the length of the way through the dye, sixteen scattered rays to the shapes behind (out of focus, but you still see what they are), light on the cut edges, holes and breaks. The dye only gets thicker towards the side on which the print stays readable. A pane is computed once and then only moved, and again while it is turned, pressed or breaks. Without a graphics card or without a script `app.css` draws a simpler pane in the same colours.
- **The sun stands in front of the wall, upper left.** Its light falls through every sheet and sign and lies on the wall close beside it (2 and 5px), in the colour of the glass and with a soft edge. That is the shadow; there is no grey one, and it does not move. The matt surface reflects the sun as a wide, faint glow, and edges turned to it glint. Scrolling moves the panes under the light, the mouse moves the light. The tilt of a phone does nothing: browsers send it only over https, and it is not missed. It has to stay so faint that you notice it only when you move: the glow covers at most 15 percent, on low contrast 5.
- **A row is milk glass:** `paper` with a breath of the poster's colour.
- **Keys have round corners** (`radius-key`, 10px). Buttons, choices, tools, hearts and fields are clear surfaces with a hairline and a small shadow (`key`). They give way under the finger (scale 0.97). Straight is paper, round is a key, so the two are never mixed up. No circles.
- **Choices share one strip**, the chosen one is filled with `ink`.
- No outlines. Separate things by gaps: `fold` (12px) between sheets, 10px between rows.
- **The wall catches the colour.** The first sheet of a page throws its colour on the wall behind it, running out after 900px. How strongly is computed (`look::flood`): secondary text keeps 4.5:1, and by night it is a breath only. *Ruhige Wand* turns it off. Pages of venues and artists without colours of their own take it from their next date. The heading of a day stands on the wall. While it sticks a clear pane fades in around it, the word stays where it is, and the next day pushes it away.
- **Perforation means: this can be torn.** Never use it as decoration. A plain 2px gap is a scissor cut.
- **Holes are holes.** They are cut out of sheet and stubs with a mask, so whatever lies behind shows through: the wall and its colour, the next sheet of a pile, the answer below a swiped row. Never paint a dot. Both halves use the same pitch over the same width and overlap by a pixel, so they always meet. What is left after tearing has a torn edge and nothing beside it.
- **A surface means you can press or tear it.** What is only read (who plays, where, the text) stands on the wall without a box and gets its rank by size and room. A page of grey boxes of the same size looks unfinished, because nothing in it is more important than the rest.
- **Close, not cramped.** A tool for every day shows much at once: page titles 40 to 64px, headings 23px, rows 48px. Only posters are loud. Room goes between groups, not inside them.
- Nothing is tilted, except a stub that still hangs on (answer: maybe).

## Motion

Between hand and screen: **glass, not rubber.** It does not bend. It holds, a crack runs along the holes, and it is off at once, with a few splinters. What a finger throws keeps its speed and falls. What the page does on its own is off at once and stops firmly. Nothing bounces, wobbles or swings past its place. Code in `motion.js`; the tokens are `--snap` (the curve), `--quick` (120ms, small things) and `--move` (240ms, things that travel). Only what is thrown or opened takes longer.

| Move | When | How |
| --- | --- | --- |
| Break | you tap a stub | a bright crack runs from hole to hole in five steps, 90ms, then it is off with a few splinters and flies: a yes to "Dabei" in the menu, a no drops |
| Pull | you drag a stub on A4 | it holds still for 28px while the crack follows the finger, then breaks off with a short vibration and leaves with the speed of the finger; too short, it is back at once |
| Stamp | an answer is in | the word hits the sheet, 120ms |
| Hang | you answer maybe | the stub tears and stops at 7 degrees |
| Pile | you answer in Discover | the rest of the sheet leaves, whichever side is up (yes up, maybe aside, no down); the next one is there already and moves up by the thickness of the pile |
| Turn | you turn a poster over | it follows the finger, keeps its speed, darkens while it is turned from the light and stops flat |
| Swipe | you swipe a row | the word grows once letting go would count; the row comes back from that side with its answer |
| Choose | you change view or filter | the filling slides to the new choice at once, posters move to their new place, new ones come up |
| Open | you open an event, or go back | its poster moves out of its place into the page and back, 280ms; two prints never fade into each other |
| Press | you touch a key or a poster | it gives way (0.97, a poster 0.985) and is back in 120ms |
| Colour | another sheet hangs first | the colour of the wall changes over 280ms |
| Change page | you follow another link | the new page is pasted over the old, 240ms; the frame stays |

- **Nothing waits for a movement.** Copies of the paper fly above the page, the page below has moved on already.
- Only `transform`, `opacity` and `filter` move, so that it stays smooth on an old phone.
- Movement answers the hand. Nothing moves by itself except the column in the mark (see Mark). No loading shimmer: an empty wall says what is being read right now.
- With reduced motion every state appears at once and nothing vibrates.

## Words

- Speak to one person, informally (du), in plain verbs: "Ort hinzufügen", "Testlauf starten".
- Answers are "Ja", "Vielleicht", "Nein", and the same words go to the calendar.
- Give the reason, not a score: "Weil du Hof 12 folgst." Never "87 % Match".
- Say where a fact comes from: "Quelle: hof12.example, gelesen vor 2 Stunden." If a model shortened the text, say so in words. No sparkle icon.
- Prices are "frei", "Hut" or an amount.
- An empty wall gives the next step: "Hier hängt, was du folgst. Folge einem Ort, dann hängen hier seine Events."
- An error names what broke and what to do: "Open Ground ließ sich nicht lesen. Wir versuchen es in 3 Tagen wieder. Jetzt neu versuchen."

## Guests

A wall of real posters looks coherent because format, glue and tear strip are the same, not because the posters are.

| Theirs | Ours, on every sheet |
| --- | --- |
| Paper colour and ink colour, for the whole sheet; typeface of the title | A-series format and size |
| Mark, top left, in place of the venue's name | Date, facts and stubs in our type |
| Motif, on A4 only | Date and facts at the foot, in this order |
| | Stubs, perforation, paste strip, motion |

**On their own page the guest is the host.** The page of a venue or an artist wears their colours: the wall is their paper, text their ink, surfaces lie in between. Frame, type, order and stubs stay ours, so nobody has to find their way again. Posters on an artist's page show the venue's colours, because there the question is where. The page of an event wears what its sheet wears.

- **Precedence.** Colours: chosen for the event, then after its own poster (ADR 0031), then after the picture of an exhibition (ADR 0035), then artist, then venue, then house poster. The mark is always the venue's, because it says where to go. A curator gives an event its own colours and face on the event's page; it starts with what the sheet wears already and holds for this event only. It travels with the event, but never replaces what was chosen on the receiving instance.
- **Our motifs.** Every sheet, also a house poster, carries abstract shapes behind its text: after the original poster if a model has seen it, else made from the names. They fill the sheet and are cropped at its edges. Shades take at most 16% of the ink, the second colour is paled until the ink reaches 7:1, or halfway between 4.5:1 and what the paper itself has if that is less. The glass shows it in its own colour, never in the ink. No gradients, outlines or pictures, no animation. Never from an image AI.
- **Quieter when smaller.** Sheets carry a motif, the timetable and the calendar only the colours. Pictures by the organizer, if they ever come, are for A4.
- **Mark.** One colour, printed in the guest's ink, 36px high on A4 (24px below a motif), 20px on A6, times `--ms` so that square marks are as present as long ones. It is a mask, never a picture: no boxes, no second colour.
- **The organizer's motif.** Shown whole or cropped at the edges only. No text of ours on it, no tint, no animation.
- **Type.** The title may speak in one of five faces, the one closest to the guest's own: narrow (ours, Bricolage), wide (Archivo), serif (DM Serif Display), mono (JetBrains Mono), round (Fredoka). Set `data-face`; the server measures it, so titles keep fitting. Dates, times and facts stay in ours, so the wall can be read at a glance.
- **Where it comes from.** Colours, face and mark are read from the guest's website as a proposal. Only colours that are used on the page count, not those of cookie banners, mouse-overs or unused components; a black and white site stays black and white. Marks of sponsors and partners are left out. If a site has several marks of its own, such as a written name and a symbol, the likeliest is proposed and all are offered. Whoever runs the instance can change them. A house of a venue prints its own name as lettering, because the logo of the website is the same for all houses. The venue's logo and an uploaded one are on offer (ADR 0066).
- **Orange.** A guest may use orange paper. The stubs stay below the perforation and keep their words.
- **Rights.** A mark names the venue whose event it is, and is printed only on the instance that chose to. A motif comes only from the venue, the organizer or the artist. Flyers and story images are still deleted after extraction.
- **Quiet wall.** Offer a setting that shows every event as a house poster.

```toml
[venue.look]
paper = "#0c0c0c"
ink = "#b6ff9c"
mark = "kellerclub.svg"
```

## Pictograms

Eight solid pictograms on a 24px grid, single colour. The word is always on the same sheet or row. Do not use emoji or an icon font.

The navigation has solid icons on the same grid (`labels::sign`), 20px, always with their word: beside it on a desktop, below it on a phone, as a label on pointing when the side bar is folded. Only the search, *Neu* and the settings on a phone go without. Icons are for finding the way, not for buttons with words. Two exceptions: the heart in a row (*Folgen*, outlined to begin, filled once pressed), and the row of small tools at an event, icon above word as in the navigation.

## Plugins

A plugin gets a **band**: one strip of `paper` with the plugin's name first. It may use `paper`, `ink`, `ink-2` and both text styles. It may not use `tear`, `paste` or the stock colours, change a sheet's guest look, or add a perforation.

On a sheet and in a row a plugin gets a **badge**: a pictogram and a word or two, small, in the ink of the sheet, above the date. There is always a word. Friends who go there come first: "7 gehen hin" (ADR 0061), or while there is no number yet "Jana und Tom gehen hin" (ADR 0050). On a small sheet they are no badge but a **label** in `paste`, stuck over the upper edge: "Jana und Tom". Of plugins there are two per event at most, in one line, and a second one that does not fit is left out (ADR 0048).

A plugin's **summary** is a sheet of `paper` with a title, up to five tags as links, each with its number and a bar in `ink`, and the plugin's name at the foot. We draw it, the plugin only gives title and sentence (ADR 0045). It stands beside a list or below the wall, never between posters.

## Finding your way

- **The wall is what you follow.** Venues, artists and series, where friends go, and what circles or the person entered. Another city shows all that is on there. An empty wall suggests venues nearby, each with its heart (ADR 0068).
- **The wall is for what is still open.** Whatever got a yes or a maybe is under *Dabei* and leaves wall and list with the next visit. The calendar keeps it, because there the question is what lies around it.
- **By day.** The wall goes from day to day, each with its heading. A day has up to four sheets: where friends go first, then the best match, a venue two at most while others have something. What else there is on that day is behind *noch 3* beside the heading. After sixteen sheets no further day is begun, and beyond two weeks only while fewer than four hang. On a phone each day is a row to swipe and its heading stays; on a desktop all days share one grid and the heading stands above the first sheet of its day.
- **Then what is new.** What was found in the last three days is marked *Neu*. If it is on a day without a sheet for it, it hangs after the days under *Neu gefunden*. If more than half of all events are new, nothing is. Discover still deals the new ones first.
- **Friends are on the posters.** Their names are on the label of the sheet. What did not get a sheet on its day follows under *Da gehen deine Leute hin*, four at most; the rest is under *Dabei*. With a filter, in the list, the calendar and another city that row is left out.
- **After an evening one question.** *Wie war’s?* is the rest of its ticket, in the colours of the evening, with three stubs: *Gut*, *Nicht so* and *War nicht da*. It hangs on the wall for a week, for the last evening only. Later it can be said under *Dabei* and on the event's page. Nobody is asked twice.
- **What is on for a while is a bar** under *Läuft länger*, the one that closes first at the top. The longer it stays, the longer the bar.
- **One event, one place per view.** Below the wall is only what is not on it. Someone who wants everything by date switches to the list or the calendar.
- **By date means by day.** A list in order of time has a heading per day, which stays in view, and its rows say only the time.
- **Do not repeat the page.** On a venue's page the rows leave out its name and distance. Beside a sheet the tiles for beginning and price only appear with something the sheet does not say.
- **Tools are folded.** What only curators need (*Aussehen*, *Quelle*, *Angaben*) are closed rows under *Verwalten*. A link into one opens it, and one with a problem is open already.
- **Fill the width.** On a desktop short rows stand in columns, and what belongs to a page (calendar address, tools) stands beside its list.
- **When and what combine.** The stack is the choice of days: a tap shows only that day, another one all of them. Below Friday to Sunday stands the way to the plan of the weekend. The kind filters carry their paper colour, so they are also the key to the stack. On a phone view and filters share one key that says what is chosen.
- **What plugins say is a filter, too.** Each plugin with a note about something here gets a key of its own after the kinds, with its name. With tags it opens a menu, each tag with the number of events it would leave; without tags it is a simple toggle. Tags of one plugin add up, different plugins have to agree. On a desktop the menu lies above the wall, on a phone it opens in place. It stays open while you choose.
- **Back means back:** to the page you came from, at the same scroll position, and the link names it. To take back an answer the words are "Ändern" on the ticket and "Rückgängig" in the message.

## Accessibility

- Every text pair holds at least 4.5:1 in both themes. The tightest is `ink-2` on `wall-bare` with 5.4:1 by day.
- Touch targets are at least 44px. With a mouse 36px are enough (`--hit`). The one exception is "Ändern" in a timetable row, with 24px.
- Stubs are real form buttons and work without JavaScript. Their accessible name contains the event ("Ja: Plattenabend").
- After tearing, focus moves to "Ändern", so every answer can be undone at once.
- Guest colours are checked before they are shown. Below 4.5:1 the ink becomes black or white.
- Focus is a solid 3px ring in `ink`.

## Mark

The mark is the Litfaßsäule: the place where posters are pasted up, pasted over and torn off. It stands left of the name, which is set in lower case in Bricolage Narrow.

- **It turns when you scroll**, 0.22 degrees per pixel, and one poster further when you change the page. Down turns it left, up turns it back.
- **Perspective.** The column is seen slightly from above, like its two rings. Every poster edge is an arc of the same ellipse (123 wide, 21 high). A poster narrows towards the edge and never slides flat across the body.
- The posters use the paper colours, `tear`, `paper` and one guest pink. Print on them appears from 90px height, below that they stay plain.
- With reduced motion the column stands still.
- For one-colour uses (favicon, stamp, print) use the plain mark without posters.

## Values

| Token | Day | Night | Use |
| --- | --- | --- | --- |
| `wall` | `#f4f2ed` | `#161818` | The ground everything is pasted on. Page background and gaps. Never a text box. |
| `wall-bare` | `#e6e3dc` | `#222525` | Glue mark left by a poster you tore down (answer: no). Nowhere else. |
| `paper` | `#ffffff` | `#303434` | Paper without a category: timetable, stubs, bands, fields, secondary buttons. |
| `ink` | `#141414` | `#f5f6f3` | All text on wall and paper. Fill of the one main button and the pressed toggle. Focus ring. |
| `ink-2` | `#524e47` | `#b9bebb` | Secondary text on wall, wall-bare and paper: venue in a row, source, placeholder. Not on stock colours. |
| `on-ink` | `#ffffff` | `#000000` | Text on ink. |
| `tear` | `#ff4f00` | `#ff4f00` | Signal orange. Appears with your decision: tearing the Yes stub, the word Dabei, your slips in the stack. A fill, never a text colour. |
| `on-tear` | `#000000` | `#000000` | Text on tear. White on orange is not allowed (3.3:1). |
| `stock-loud` | `#ffd43b` | `#ffd43b` | House poster paper for listening and dancing: Konzert, Party. |
| `stock-watch` | `#9db8f2` | `#9db8f2` | House poster paper for sitting and watching: Film, Lesung, Ausstellung. |
| `stock-join` | `#3fb87a` | `#3fb87a` | House poster paper for taking part: Treff, Workshop, Markt. |
| `on-stock` | `#000000` | `#000000` | Text and pictograms on all three stock colours, day and night. |
| `paste` | `#000000` | `#f5f6f3` | Paste strip: cancelled, new date, clash. Always carries a word. |
| `on-paste` | `#ffffff` | `#000000` | Text on paste. |

| Token | Value | Use |
| --- | --- | --- |
| `cut` | `2px` | Between the days of the calendar. |
| `fold` | `12px` | Gap between sheets on the wall. |
| `pad` | `10px` | Inside an A6 sheet. |
| `pad-a4` | `12px` | Inside an A4 sheet, a band or a field. |
| `edge` | `16px` | Page margin on a phone. |
| `block` | `24px` | Between sections. |
| `edge-wide` | `24px` | Page margin and column gap on a desktop. |
| `hit` | `44px`, with a mouse `36px` | Height of everything you press: buttons, toggles, navigation. |
| `radius`, `radius-key` | `4px`, `10px` | Paper, and what is pressed. |
| `lift`, `float` | shadows | On the wall, and above the page. |
| `key` | shadow | What is pressed. |
| `format-ratio` | `1.414` | Long side divided by short side, for every sheet. |
| `perf-hole` | `3px` | Radius of a perforation hole. |
| `perf-pitch` | `10px` | Distance between holes. |

## Components

### Mark

The turning Litfaßsäule. Put the plain mark inline with an empty `<g class="turn"></g>` after its first path, then call `Happenings.column(svg, angle)` with the angle in degrees. Set `--mark-gap` to the colour of the ground behind it.

### Ticket

One event as a sheet of A-series paper. Send title, date, time, category, venue, distance, price and a size of `a4` or `a6`.

- Head: venue as mark or name, and the pictogram. Middle: title. Foot: date and time, then category, distance and price.
- Use A4 only where one event is alone, see One size for all.
- On a wall put sheets in `hp-wall`: 2, 3, 4 or 5 columns by its own width. By day use `hp-board` with a `hp-row` per day: a row to swipe below 760px, then 3, 4 or 5 columns.
- The headline is the title or the people, see Who comes first. Below it, small, whatever of the two is left.
- Order on the wall: see Finding your way. Offer the timetable below it for order by date.

### Discover

One sheet after the other, in the order of the wall: what they follow, and at most every tenth a suggestion like something they went to. That one has the label *Vorschlag*, and its sentence says which evening it comes from.

- **Desktop:** the sheet as large as the window allows, beside it what there is to know (who plays, with *Folgen*, text, times, price), and the next four sheets as A6.
- **Phone:** only the sheet. It turns with the finger, sideways and in perspective, or with a tap, and has the same facts on its back. The stubs stay below it. Without a script a link *Umdrehen* does it; with one the link is only there for keyboards and screen readers.

### Event page

Set like a programme. On a phone the sheet runs from edge to edge, below it the strip with kind and genres, the text, one large button for tickets, then the small tools. Names and place are the size of headlines, their headings are small. Other events are timetable rows. Why it hangs here, the source and the tools for curators are folded at the foot; the line of the source is readable without opening it. On a desktop the sheet stays in view beside it.

A strip of the poster says what kind of evening it is: pictogram and kind, and as large as a headline the genres or kinds of art, in the guest's typeface. The same strip stands on the event's page. We show what the event's own page or its text names, or else what those on stage are known for, never a guess.

What the back says, in the order of the decision: when and what it costs, sales to come, what they already have on that day, the text, tickets and website, who plays (genres, seen before, where else), where and how to get there, what else comes there, why it hangs here, the source. What we do not know is left out, without a gap.

Beside a name we can play stands a key with a triangle (`play`). It opens the provider's player at the lower edge, above the navigation on a phone and at the right on a desktop, where it stays while the page moves. The key is filled with a square while its player is open; the same key, the cross or Escape closes it. There is only one, and it is loaded by the tap, never before.

### GuestSheets

The same event as house poster, with colours, with mark and with motif. Send `paper` and `ink` as hex values, `mark` as inline SVG with `currentColor`, `art` as image. All looks shown here are invented. Rules: see Guests in the brand book.

### TicketStates

The state of an event is the state of its paper.

- **Yes:** all stubs are gone. Your stub is in Mein Abend.
- **Maybe:** the stub hangs by one corner.
- **No:** the poster is off the wall and only its mark stays. Remove it on the next visit.
- **New date:** strip with the new date in full size, the old one below it. Your yes becomes open again, because the new date may not suit you.
- **Cancelled:** strip with the word above the date. No stubs.

### TimetableRow

The same event as a strip, ordered by date.

- Use it for everything that did not become a sheet, for search results and for venue pages.
- Its left end is cut from the poster: the guest's paper, ink and shapes, with time and pictogram on it. The title is in the guest's typeface.
- Below the title: where (pin, the venue's mark or name, distance), what (kind and the smaller of title and people), and with a heart whom you follow. On the right *Neu* and the price.
- With a finger you swipe it: to the right *Vielleicht*, further *Ja*, to the left *Nein*. The strip follows the finger, the answer lies below it, and the phone ticks when it changes. Letting go earlier does nothing.
- On a phone it shows one stub, Ja, because there is no room for more; the event's page has all three. From 760px on it has all three itself.
- Titles wrap and are never cut off.

### Stack

The next two weeks as piles of paper, one slip per event in its category colour.

- Your own events are orange, taller, and lie at the bottom of the pile.
- On the wall each day shows only that day, in the calendar it leads there. Give the link a name with day and count.
- On the page of a single day use one pile per hour.
- Guest colours do not appear here: this is about kinds of events.

### Calendar

All coming days side by side, as one band that scrolls sideways.

- It is a band and not a month grid, because a band glides under a touchpad or a finger and has no page to turn. Scrolling is the browser's own; a script never moves it by itself.
- A day with events is as wide as a slip, a day without is narrow. Ten and more empty days in a row, beyond the next two weeks, are one narrow column.
- A slip has time, headline, kind and venue in the guest's colours. The headline is the people or the title, as in lists (see Who comes first). It has no stubs, the whole slip leads to the event. A given answer lies at its foot, *Dabei* in `tear`.
- Month and day stay in view while you scroll. Today is filled with `ink`.
- The stack above it shows on `paper` which days are in view and leads to them, the months do the same. Days are places here, not filters. On a phone the stack is left out, the band says the same.
- The band is as high as the room that is left. Only a day with more slips than that scrolls downwards.

### Evening

The stubs you tore off, in order: panes in the colours of their posters, holes on top, with time, title and venue. On a wide window the day stands beside its evening.

- State the walk between two events in minutes.
- A clash says by how much, between the two. Do not block it: people leave early.
- A maybe lies in between as milk glass and says *Vielleicht*. A missing ticket is said on the stub.
- What goes on for weeks has no evening. It comes last, whatever ends first on top.

### Band

A plugin's note about an event, and the imprint below it. Name first, then one sentence, then its tags as links to everything else that has them. Several bands stack with 2px between them.

### Controls

Buttons, toggles and fields for everything that is not an answer to an event.

- One main button per view, filled with `ink`. Never orange.
- What the hand can do without a button is said once in small print, until the person has done it.
- The rest of a long list comes by itself near its end. *Mehr zeigen* stays for everybody without a script.
- Toggles filter at once, without a button to confirm. So do the settings, see there.
- *Folgen* is a heart: outlined, and filled once pressed. In rows and on signs it stands alone, among the tools of a page it has its word (*Folgen*, *Gefolgt*).
- Fields, buttons and choices have a surface. Checkboxes, folded parts and lists of names stand on the wall without one.
- What is ticked has a tick.
- Labels stay visible above the field.

### Settings

One thing to set is one part of the page: what it is about on the left, the controls on the right, on a phone below each other.

- **Each setting lives in one place.** What is done where it belongs has no second page here: following is the heart, how far to look around is the name of the place above the wall. The settings only link there.
- **Saved at once.** A choice, a tick or a field counts as soon as it is left, and a message says *Gespeichert*. What was refused goes back to what it was. A button is only for what has to be complete first (address and key of a model), what everybody can read (who runs the instance), and what adds or deletes something.
- **Show what it does.** Under *Farben* hang the next sheets of the person's own wall and change with the choice.
- Whatever cannot be undone, and long lists, are folded.

### VenueSign

In a list a venue hangs out its sign: its colours, typeface and shapes, its logo or its name as large as fits, below it (with a logo also the name) place, distance and number of events. Two beside each other on a phone. Those somebody follows take the full width and say what is next. A venue without colours has paper.

Everything with a website is added in one field. The page then says in one sentence what it found and asks if that is right; the black button is the yes. What can be changed is folded below. If we do not know what it is, the question comes first and nothing is chosen.

Houses of one museum hang below its name, with a line that says how many there are. The page of the museum shows their signs above the dates; the page of a house says where it belongs. If nobody knows in which house something is, only those who may answer are asked, with one button per house.

A suggested venue has the same sign. Instead of the next event it says why it is suggested, then the evening that speaks for it, and has its two answers below: *Folgen* or *Hinzufügen*, and *Nichts für mich*.

With more than a dozen venues the page begins with a search and the biggest cities as chips. It shows 24 at a time, those where something is on first, and a button says how many are left. Venues whose programme is worth reading hang above them as suggestions with *Programm lesen*.

### Masthead

The page of a venue or an artist begins with the name as large as on a poster, on shapes thrown from the name. Below it the tools as a row of icons: *Folgen*, *Website*, *Route*, *Abonnieren*.

### Exhibitions

Under *Museen* every exhibition is a sheet in its own colours with its last day, with whose work it shows, a few sentences, and three stubs: *Will ich hin*, *Hab ich gesehen* and *Nichts für mich*. Once seen it loses its colour.

- The picture its page offers for links, or else the one right below its title (ADR 0037), lies in the pane itself, from edge to edge at the top, without text, tint or shapes of ours on it. The glass and the stubs take the colour that leads in the picture, so both are one piece. At the foot stands where it comes from (ADR 0035).
- The colour goes with the exhibition wherever its sheet hangs. On its page the picture stands above the text. A quiet wall shows neither.
- *Nichts für mich* leaves a line in the same place with *Doch zeigen*. With the next visit it is only under the choice *Nichts für mich*.
- Nobody plays at an exhibition. The names are headed *Künstler\*innen*, at a reading *Wer liest*.

### Pictograms

Categories, their pictogram and the paper they are printed on. Konzert to Markt come from the December drafts. Ausstellung is new, because exhibitions are planned for phase 3.

### Navigation

Five places and the settings, in words. The current one gets a mark in `ink` and `aria-current="page"`: a bar on a desktop, a capsule on a phone.

- **Desktop:** in a column on the left, icon and word. The places are at the top, *Einstellungen* stands apart at the bottom left. Beside it the column folds to its icons; the device remembers that.
- **Phone:** a pill that floats above the page, with the five places, icon above word. Beside it, on the right under the thumb, the search as a round key, and above that a smaller one for *Neu*. That one is missing in the settings, on the form itself, and in *Entdecken* on a low screen, where it would cover the answers. The settings are an icon at the top right. The words get smaller on narrow phones, the pill never wraps or scrolls, and it stays where it is while the page moves.
  - *iPhone:* clear, tinted glass after Apple's tab bar. The current place is marked by a capsule from edge to edge of the pill.
  - *Everywhere else:* an opaque surface in the colour of the page after Material 3. The capsule lies only behind the icon.
  - The capsule slides to the next place and stops there. It is a shade of the ink, never a colour of its own.
- **Jobs** is the first page under *Diese Instanz* in the settings, for whoever may add venues. The number beside it says how many questions wait for a person. The page goes from what runs now over what needs somebody and what is stuck to what waits and is done; the last two are folded, by kind of job. A question is one row with its answers as buttons; if the model proposes one, that button is the filled one. What the model decided itself stands below, with reason, proof and *Rückgängig*. *Wann was läuft* shows a week back and a week ahead as one bar per day, each a link to the jobs of that day: black for what ran, grey for what is planned.
- **Szene** has five parts: *Orte*, *Künstler\*innen* and *Reihen* for whom one can follow, *Links* and *Vorschläge* for whoever looks after them. It opens with *Orte*. The list stands beside the page as in the settings, with how many there are; on a phone it is a strip above it. *Links* shows every page we read, how that went, and as small signs in their colours where its events go.
- **Neu** stands beside *Suche* at the top right on a desktop and above it at the lower right on a phone, and leads to the form for an event of your own. They are no part of *Aktuell*: on their pages the bar stays away and the word at the top is underlined.
- **Museen** has a card per house instead of a wall: exhibitions last for months, so dates do not sort them. A strip in `paste` says *Neu* or *Noch 9 Tage*. What somebody has seen gets smaller and moves down, it does not vanish.
- **Other cities** are chips above the headline of the wall and of *Museen*. Without any there are no chips.
- **Settings** open with their list, in two groups: *Du* and, for admins, *Diese Instanz*. On a phone the list is a page that says how each area stands and leads there and back. On a desktop it stays beside the open area, and the first area is open already. The pages have the colour of the wall somebody comes from.

## App icon and shared pictures

- **Icon.** The column, cropped, on yellow. Cropped it fills the square and holds at 16px; whole it would be a stroke. Black cap, three posters, no print on them. Never orange: that stays for own decisions.
- **Shapes.** Full square for iOS and the Mac's Safari, which cut the corners. Smaller within the square for Android and Chrome on the Mac. A finished tile with rounded corners for Windows and Linux. White shape for tinted icons. All from `scripts/icons.py`; never draw one by hand.
- **Start image.** The whole column on the wall colour, nothing else.
- **Shared pictures.** An event as one large sheet in the guest's look: place and kind on top, title as large as it fits, date at the foot, perforation, and below it the wall with our name. No button, no QR code, no slogan.
- **Window.** In a desktop window without title bar our bar takes its place and leaves room for the window's buttons on either side.
