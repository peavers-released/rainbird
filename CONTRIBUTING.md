# Contributing

Thanks for looking. Issues and pull requests are welcome. For anything bigger than a fix, open an
issue first so we can agree on the shape.

`api/` is the Rust server that talks to the controller. `web/` is the React app, built on the
Astryx design system. Each rule below carries its reason, because a rule without one gets
optimised away.

## How the code fits together

### 1. The controller is one slow box that serves one client

Each request takes about a second, and the LNK module serves one client at a time. While the Rain
Bird app is open it answers 503 (or JSON-RPC -32002) and `controller.rs` retries with backoff.
Requests go through one gate, 250 ms apart. That is why one api runs, and why one task in it, the
worker (`worker.rs`), is the only thing that talks to the controller. Pages and agents read and
change the database instead (section 4), so they never wait on the controller for the schedule.
The status they read is the worker's last reading; one older than 15 seconds asks it for a fresh
one in the background. More api processes fight each other and the phone app.

### 2. Three wrong PINs lock the module out for 15 minutes

403 is a wrong PIN, 430 (or -32001) a lockout. Never loop on a 403. Trying a connection in
Settings sends one request, so a typo costs one of the three tries.

### 3. The wire format

`POST https://<host>/stick`, the body sealed under the PIN: `sha256(plain) ‖ iv ‖
AES-256-CBC(plain, zero-padded)` with the key `sha256(PIN)`. Plain is JSON-RPC
`tunnelSip {data, length}` carrying a SIP command in hex. `sip.rs` has every command we send and
its reply code, with pyrainbird's `sipcommands.yaml` as the reference. Rain Bird self-signs the
certificate, so TLS verification is off. The sealed body keeps the PIN and the commands private.

### 4. The app holds the schedule, and a worker brings the controller up to date

`db.rs` keeps the app's state in SQLite, `rainbird.db` in `DATA_DIR`: settings, names, schedules
and their runs, restriction checks and an event log. Schema changes are numbered files in
`api/migrations/`, run at start. Never edit one that has shipped; add the next.

A page or an agent changes the database and gets its answer at once. Every change to what the
controller should hold takes the next `sync.revision`. The worker reads the twelve schedule pages,
writes the ones that differ, reads them back, and records the revision it reached. A run is
pending while its revision is newer than that, and the web app shows "Sending to the controller"
until it arrives, usually within ten seconds. A failed sync retries after 30 seconds, doubling up
to ten minutes, and the web app shows why.

The worker has two queues. Starting and stopping a zone go first, even between the pages of a
sync, because someone is standing in the garden waiting. Once an hour it reads the pages again.
If someone changed a run at the controller or in the phone app, it puts the app's version
back and records what it found. The Schedules page then offers to keep the controller's version
instead (`POST /api/drift/keep`).

On a new install the runs are empty (`change` is null) until the worker reads them from the
controller, so the first sync takes the controller's schedule rather than overwriting it.

`sprinklers.rs` is the only place that reads or changes this state. REST handlers (`main.rs`) and
MCP tools (`mcp.rs`) are thin wrappers, so the web app and an agent cannot disagree about limits
(1 to 180 minutes, 0 to 14 delay days) or wording.

### 5. Settings live in the database, and the environment wins

`settings.rs` keeps the controller's address, PIN and protocol, the zone names, and the utility
to follow, in the database's `settings` row. `db.rs` creates the file with mode 0600
before SQLite opens it, because it holds the PIN. Any of them set in the environment (`RAINBIRD_HOST`,
`RAINBIRD_PASSWORD`, `RAINBIRD_SCHEME`, `ZONE_NAMES`, `FOLLOW_RESTRICTIONS`, `TIME_ZONE`)
wins and cannot change from the app, so a deployment can keep the PIN in a secrets store. The
Settings pages show such a value as locked, and the api refuses a change to it. The api never
returns the PIN, only whether one is set.

A new connection is tried before it is kept: `PUT /api/settings/controller` reaches the
controller with it, and only then saves it and hands it to the worker, which finishes what it was
doing on the old one first. The runs in use then go to the new controller, as they would to one
replaced after a fault. With no controller yet the api still starts. Every controller
call answers 503 "set one up in Settings", and the web app opens its setup page.

Before the database these lived in `settings.json`, `profiles.json` and `restrictions.json`. At
start the api copies each one in once, records it in the `imported` table, and leaves the file as
it was, so an older build still runs on the same directory. A file that does not parse stops the
api instead of being skipped.

`settings::Store` sits behind a `std::sync::Mutex`. Never call `config()` while a guard from it is
alive, for example inside a closure an argument holds: the second lock never returns and every
later request hangs behind it. Copy what you need out first.

### 6. The schedule is pages, written back whole

An ESP-TM2 keeps three programs in twelve schedule pages (`schedule.rs` has the layout). A sync
reads all twelve fresh, writes only the pages that differ, and reads each back to check it.
Writing a page sets every value on it, so a page built from a stale reading would undo an edit
made in the phone app. A change replaces the whole program, so sending it again is harmless. The
write format comes from pyrainbird's PR 673, checked on model 010A, firmware 2.10. Keep the
controller's stored cycle days, because it refuses 0.

### 7. Words: schedules and runs, not profiles and programs

The pages, the docs and the MCP tools use their own words, not Rain Bird's. A **run** is what the
controller calls a program: days, start times and minutes per zone. A **schedule** is a named set
of runs, and exactly one is in use. "Pause watering" is the rain delay, and "skip runs when it
rains" is obeying the rain sensor. Slots A to C never show on a page. The code and the database
keep the old names (`programs`, `profiles`, `profile_programs`): renaming tables buys nothing, so
read `program` as run and `profile` as schedule below.

### 8. Schedules own their runs, the controller holds three

The app keeps up to 20 schedules and 50 runs. Each run belongs to one schedule
(`programs.profile_id`), with a name unique within it, so "Morning" can be in Stage 1 and Stage
2 and editing one changes nothing else. `in_use` names the schedule in use; its runs are
`enabled` and water, and every other schedule's are not. Putting a schedule in use flips those
flags in one transaction and takes the next revision.

The controller has three slots, A to C, and `planner.rs` decides what sits in them. A run needs a
slot from 30 minutes before a start until its last zone should be done, plus 15 minutes. That end
counts the queue: the controller waters one zone at a time, so a start that comes while another
runs waits for it.

Every five minutes, and after every change, the worker plans the next eight days. It keeps what
the slots hold when it can. When it must swap, it takes out the run needed furthest ahead.
Loading is a change like any other: it takes the next revision and the worker writes the pages.
A run that waters every few days stays loaded, because only the controller knows which day its
cycle is on. A run with nothing set needs no slot.

The plan runs on the controller's clock, not the server's. The worker reads its date (`12`) and
time (`10`) once an hour and keeps the difference in the `controller` row. If four runs would
need slots at once in the next 35 days, the api refuses the change that causes it and names the
runs and the time (`planner::clash`). A slot letter still works wherever a run is named: `A` is
whichever run slot A holds now, and a bare name finds the run in the schedule in use first.

Until migration `0003_schedules.sql` a program could sit in several saved schedules at once
(`profile_programs`), so an edit changed all of them. `own_programs` in `db.rs` runs once, after
the programs are read from the controller: it picks the schedule in use (the one whose watering
programs are the enabled ones, else a new "My schedule"), gives each shared program to one
schedule and copies it into the others, files a stray that waters under the schedule in use if it was
enabled and under "Kept runs" if not, and deletes strays that never water. Older still, profiles held three programs by slot;
`upgrade_profiles` turns those into sets first. Program names once lived in settings, keyed by
slot letter, until `0002_library.sql`; `PROGRAM_NAMES` no longer does anything.

Whether the controller obeys the rain sensor is one byte of schedule page `00`, beside the rain
delay. The worker writes it back whole, and the rain delay too, one after the other, so neither
undoes the other. `00` obeys and `01` bypasses, per pyrainbird's protocol notes. The sensor's
reading (`3E`) does not change with it.

### 9. Following water restrictions puts a schedule in use once per stage

When following a utility, the api reads its stage every three hours, and 30 minutes after a check
that could not follow it (`restrictions.rs`, `follow_restrictions` in `main.rs`). Choosing a
utility in Settings checks at once. Today is the controller's date (command `12`), the day it
waters by.

For West Travis County PUA it reads the homepage ("currently under Stage N") and the
watering-schedule notice ("Stage N restrictions, effective <date>"). A notice whose date has come
wins only when the homepage agrees. When they disagree it holds the schedule and reports the
problem, because a wrong stage risks a fine either way. A notice for a later date shows as
upcoming and changes nothing yet. If the utility's wording changes, the check reports that it
found no stage and the schedule stays as it is.

Each stage maps to a rule (`restrictions.rs` `RULES`): `stage-1` to `stage-4`, and
`stage-3-winter` for stage 3 from November to February, when that utility bans in-ground
irrigation. A schedule can be for one rule (`profiles.rule`, set on the Schedules page or in
Settings › Water restrictions), and at most one schedule is for each. Migration 0003 set the rules
from the old names (`Stage 1`, `Stage 3 winter`), and a rename no longer breaks the link. The
schedule for the stage's rule is put in use only when the rule differs from the one last applied,
recorded in `restriction_applied`, so a schedule chosen by hand lasts until the stage changes. A
rule with no schedule is reported, never guessed. The schedules carry the watering days a
household is given; the code knows only the stage.

To add a utility, add a `Source` in `settings.rs` and a reader beside the current one in
`restrictions.rs` that returns the stage and any dated notice.

### 10. The api can keep the controller's clock

The controller waters by its own clock, which Rain Bird's cloud sets; it knows no time zone and
no daylight saving of its own. A controller kept off the internet drifts a few seconds a day and
stays an hour out from March or November. With a time zone set (`time_zone` in settings, or
`TIME_ZONE`), the worker's hourly clock read (`local_minute`) compares the controller's clock with
this server's, which NTP keeps, in that zone (`clock.rs`). More than 15 seconds off, it sends
`SetCurrentDateRequest` (`13`) and then `SetCurrentTimeRequest` (`11`), in the layouts the date
and time replies use, reads the clock back, and logs a `clock_set` event with how far off it was
before and after. It leaves the clock alone while a zone waters, since a jump could cut a zone
short or water it twice, and in the two minutes either side of midnight, where the two commands
could straddle the date. With no time zone set it never writes the clock. The zone database is
bundled into the binary (`jiff`'s `tzdb-bundle-always`), because the image has none.

### 11. No sign-in, but no cross-site writes

The app is for a home network. Anyone there can water the garden, as they can with the phone
app. `same_origin` (`main.rs`) refuses writes whose `Sec-Fetch-Site` is cross-site or whose
`Origin` does not match `Host`, so a web page cannot drive the sprinklers through a browser on
the network, and DNS rebinding cannot reach `/api/mcp`. Clients that send no `Origin` (agents,
curl) are fine.

### 12. The web app is one shell, styled by the theme

`web/src/theme/rainbird.ts` is the whole look: colours, type, corners, motion, and the `--rb-*`
sizes of the chrome. `astryx theme build` turns it into CSS before every dev, test and build run.
`web/src/kit/shell.css` draws what component props cannot (the rail, the inset page, the bar
above it, the sub-nav, the week track) from those tokens only. Change the feel in the theme, never
page by page.

The app has four areas: Home (what is happening now and next), Zones (water one now, rename
it), Schedules (one page per schedule in its sub-nav, the one in use first, with its runs) and
Settings. The Schedules sub-nav is built from the live schedules (`areasWith` in `nav.ts`,
`useAreas` in `shell/areas.ts`), so the rail, sub-nav and palette all list them.
`web/src/shell/nav.ts` lists every area and page. The rail, the sub-nav, the phone menu and the
command palette (⌘K) all read it, so a new page is one entry there and one route in `App.tsx`.
Pages are built from Astryx components and `web/src/kit/kit.tsx` (page heads, sections, setting
rows). No raw `<div>`s, no hex colours, no pixel sizes in pages. `npx astryx help` lists the
components and their docs.

`web/src/data.tsx` holds what every page shares (status, schedules,
restrictions, settings) and polls it while the tab is visible: status every five seconds, the
schedule every minute, and every three seconds while a change is on its way to the controller.
Pages read it with `useLive()` rather than fetching their own copy.

## Checking a change

- api: in `api/`, `cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test`.
  The MCP tools are tested through JSON-RPC against a fake controller (`controller/fake.rs`): a new
  tool needs a test in `mcp/tests.rs` and all four of MCP's hints.
- web: in `web/`, `npm install --no-audit --no-fund`, `npm test`, `npm run build`, then
  `npx astryx doctor --built .`.
- Against a real controller: `cp api/.env.example api/.env`, fill in the address and PIN, then
  `set -a; . api/.env; set +a; cargo run` in `api/` and `npm run dev` in `web/`. Or leave the
  file empty and connect from the setup page. Reading is safe. Starting a zone waters the garden,
  and a run with start times in the schedule in use waters it later. To try a schedule write, add a
  run to a schedule that is not in use (it never reaches the controller) or one with no start
  times, then delete it.
