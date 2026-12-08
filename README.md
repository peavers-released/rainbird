# Sprinklers

Sprinklers runs a Rain Bird irrigation controller from your own network. It talks to the
controller's LNK WiFi module directly, as Rain Bird's phone app does on your WiFi, so there is no
Rain Bird account and no cloud. You get a web app for the house, and an MCP server and REST API
for agents and scripts.

It is tested on an ESP-TM2 (model 010A, firmware 2.10) with an LNK2 module. Other LNK
controllers should read status and water zones by hand. The schedule and the rain sensor switch
need the ESP-TM2's schedule layout, so on other models the app says they are not supported.

![Home while zone 5 waters: stop button, the schedule in use, restriction stage, rain sensor and the next seven days](docs/images/home.png)

## What it does

- **Home.** What is watering now, or when the next run starts, with one button to stop it, water a
  zone, or pause watering. Below it, the schedule in use, the restriction stage, the rain sensor and
  the next seven days on a 24-hour track.
- **Zones.** Every zone by name, with the minutes the schedule in use gives it. Water one now for
  1 to 180 minutes, or rename it.
- **Schedules and runs.** A run waters some zones on set days at set times: weekdays, every few
  days, or odd or even days, up to four start times, and minutes for each zone. A schedule is a
  named set of runs, such as one per water restriction stage. One schedule is in use at a time;
  the others wait. Each run belongs to one schedule, so editing it changes nothing else. The app
  keeps up to 20 schedules and 50 runs, and the controller holds three runs at a time, so the api
  loads the ones in use onto it ahead of their starts. The editor warns when starts run into each
  other, and the api refuses a change that would need four runs on the controller at once.
- **Pause watering.** Hold the schedule back for 1 to 14 days, after a soaking. Watering by hand
  still works.
- **Rain sensor.** Whether it reports rain, and whether runs are skipped while it does.
- **No cloud needed.** The controller can be kept off the internet entirely. Rain Bird's cloud
  normally sets its clock, so with that cut the app can keep it right instead (Settings ›
  Connection › Clock): every hour it sets the clock when it is more than 15 seconds off,
  daylight saving included.
- **Water restrictions.** Pick your water utility and the app reads its stage every three hours.
  Choose a schedule for each stage, and when the stage changes the app puts that schedule in use.
  West Travis County PUA in Texas is the only utility it reads so far. Adding another is one
  reader in `api/src/restrictions.rs`.
- **Settings in the app.** The controller's address and PIN, zone names (the controller numbers
  its zones) and the utility to follow. The first start opens a
  setup page.
- **Agents.** An MCP server at `/api/mcp` with 16 tools, which call the same code the pages do.

## Screenshots

| | |
|---|---|
| ![A schedule: its runs, the restriction stages it covers and its next seven days](docs/images/schedule.png) | ![Editing a run: days, start times and minutes for each zone](docs/images/run.png) |
| **A schedule.** Its runs, the stages it is used for and its next seven days. | **A run.** Days, start times and minutes for each zone. |
| ![Zones by name, with the minutes the schedule in use gives each](docs/images/zones.png) | ![Home in the light theme](docs/images/home-light.png) |
| **Zones.** Water one now, or rename it. | **Light theme.** Or follow the system. |

## Running it

You need the controller's IP address (give it a fixed one on your router) and its PIN, the
"controller password" set in the Rain Bird app. Three wrong PINs lock the module out for 15
minutes.

With Docker, on any machine on the same network as the controller (amd64 or arm64, a Raspberry
Pi included):

```sh
curl -O https://raw.githubusercontent.com/peavers-released/rainbird/main/compose.yaml
docker compose up -d
```

Open http://localhost:8080 (or the machine's address) and connect the controller. `compose.yaml`
runs the two images, `peavers/rainbird` (the api) and `peavers/rainbird-web` (nginx serving the
web app and proxying `/api` to it), and keeps the api's data in a volume. `latest` follows `main`;
every build is also tagged with its commit.

For development:

```sh
cd api && cargo run                      # the api on :8080, data in api/data/
cd web && npm install && npm run dev     # the web app on :5173, proxying /api
```

Open http://localhost:5173 and connect the controller. The api keeps its state in
`rainbird.db`, a SQLite file in its data directory (`DATA_DIR`, `data` by default): the
controller, zone names, schedules and their runs, the utility to follow and a log of what happened.
It holds the PIN, so the file is readable by its owner only. Older installs kept these in
`settings.json`, `profiles.json` and `restrictions.json`; the api copies them in once and leaves
them in place.

`api/Dockerfile` and `web/Dockerfile` build the two images. Run one api only, see below.

### Environment

Every setting can also come from the environment. A value set there wins over the app's and shows
as locked on the Settings pages, which suits a PIN kept in a secrets store.

| Variable | Pins |
| --- | --- |
| `RAINBIRD_HOST` | The controller's address |
| `RAINBIRD_PASSWORD` | The PIN |
| `RAINBIRD_SCHEME` | `https` (newer LNK firmware, the default) or `http` (older modules) |
| `ZONE_NAMES` | JSON, zone number to name: `{"1":"Front lawn"}` |
| `FOLLOW_RESTRICTIONS` | `wtcpua`, or `off` |
| `TIME_ZONE` | The IANA time zone to keep the controller's clock in (`America/Chicago`), or `off` |
| `DATA_DIR` | Where `rainbird.db` lives |
| `PORT` | The api's port, 8080 by default |

`api/.env.example` lists them with notes.

## The controller is slow and serves one client

Each request takes about a second, and the module talks to one client at a time. While the Rain
Bird app is open on a phone, the module answers "busy". The api retries, then the page says so.
Run a single api, because two fight over the module.

So the app does not wait on it. A change to the schedule is saved in the app at once, and the api
sends it to the controller in the background, usually within ten seconds. Until then the run
shows "Sending to the controller". Once an hour the api reads the schedule again, and if someone
changed it at the controller or in Rain Bird's app, it puts the app's version back and offers to
keep the controller's instead.

## API

JSON over HTTP under `/api`.

- `GET /api/status`, `POST /api/zones/{zone}/start {"minutes":10}`, `POST /api/stop`
- `PUT /api/rain-delay {"days":2}`, `PUT /api/rain-sensor {"enabled":true}`
- `PUT /api/zones/{zone}/name {"name":"Front lawn"}` renames a zone; `""` gives it its number back.
- `GET /api/schedules` lists every schedule with its runs, which one is `in_use`, and `rules`, the
  water restriction stages a schedule can be for. A run has an `id`, a `name`, its `schedule`, and
  `slot` while the controller holds it. `clash` says when more than three would water at once.
- `POST /api/schedules {"name":"Summer"}` makes a schedule; `"copy_of":"Stage 1"` starts it with
  copies of another's runs. `PUT /api/schedules/{schedule} {"name":"...","rule":"stage-2"}`
  renames it or sets the stage it is for (`"rule":null` clears it).
  `POST /api/schedules/{schedule}/use` puts it in use. `DELETE /api/schedules/{schedule}` deletes
  one that is not in use. `{schedule}` is its id or its name.
- `POST /api/schedules/{schedule}/runs` adds a run:
  `{"name":"Front beds","weekdays":["fri"],"starts":["06:00"],"run_times":[{"zone":4,"minutes":17}]}`,
  or a `"frequency"` of `"odd_days"`, `"even_days"` or `"every_n_days"` with `"every_days":3`.
- `PUT /api/runs/{run}` replaces one, in the same form (`name` is optional there), and
  `DELETE /api/runs/{run}` deletes it. `{run}` is its id, its name (a run in the schedule in use
  comes first), or a slot letter for the run the controller holds there.
- Every answer's `sync.state` is `synced`, `pending` (on its way to the controller) or `failing`
  (with `sync.error`), and each run has `pending`.
- `POST /api/drift/keep` keeps the runs someone changed at the controller (`drift` in
  `GET /api/schedules`); `POST /api/drift/dismiss` keeps the app's.
- `GET /api/restrictions`, `POST /api/restrictions/check`
- `GET /api/settings`
- `PUT /api/settings/controller {"host":"192.168.1.20","pin":"...","scheme":"https"}` tries the
  controller first and keeps the change only if it answers. `POST /api/settings/controller/test`
  takes the same body and only tries it.
- `PUT /api/settings/names {"zones":{"1":"Front lawn"}}`
- `PUT /api/settings/restrictions {"source":"wtcpua"}`, or `{"source":null}` to stop following
- `PUT /api/settings/clock {"time_zone":"America/Chicago"}` keeps the controller's clock right in
  that zone; `{"time_zone":null}` leaves it alone

The MCP server at `/api/mcp` speaks Streamable HTTP with JSON answers. Its tools are `status`,
`start_zone`, `stop_watering`, `set_rain_delay`, `set_rain_sensor`, `rename_zone`, `schedules`,
`add_schedule`, `change_schedule`, `use_schedule`, `delete_schedule`, `add_run`, `set_run`,
`delete_run`, `restrictions` and `check_restrictions`. Settings stay in the app.

## Security

There is no sign-in. Anyone who can reach the app can water the garden, as anyone on your WiFi
can with Rain Bird's app. Keep it on your home network and do not expose it to the internet. The
api refuses writes from other web origins, so a page open in a browser on your network cannot
drive the sprinklers, and DNS rebinding cannot reach the MCP server. The API never returns the
PIN. See [SECURITY.md](SECURITY.md) to report a problem.

## Credits

The protocol work stands on [pyrainbird](https://github.com/allenporter/pyrainbird), which
documents the LNK module's commands.

Rain Bird is a trademark of Rain Bird Corporation. This project is not made, endorsed or
supported by Rain Bird.

MIT licensed, see [LICENSE](LICENSE). [CONTRIBUTING.md](CONTRIBUTING.md) covers how the code is
laid out and how to check a change.
