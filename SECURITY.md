# Security policy

## Reporting a vulnerability

Please report security problems privately, through GitHub's private vulnerability reporting
(the repository's Security tab, then "Report a vulnerability"). Do not open a public issue or pull
request for one.

Say what you found, how to reproduce it, the commit you tested and what an attacker could do with
it. Leave out your controller's PIN and your own addresses.

You can expect an answer within a week. We will keep you posted while we work on a fix, agree a
disclosure date with you, and credit you unless you would rather not be named.

## What the app protects

Sprinklers has no sign-in by design. It is meant for a home network, where anyone on the WiFi can
already drive the controller with Rain Bird's app. So "someone on my network watered my lawn" is
not a vulnerability. These are:

- A web page on another origin making the api act, through a browser on the home network
  (the api refuses cross-site writes and checks `Origin` against `Host`).
- Reaching the MCP server or the REST API through DNS rebinding.
- Reading the controller's PIN back from the api, its logs or its error messages, or from
  `settings.json` as another local user (the api writes it mode 0600).
- Changing a setting the environment pins.
- Sending the controller something that locks it out, bricks it or changes it beyond what a page
  or tool asked for.

Exposing the app to the internet is outside what it is built for. Put it behind your own sign-in
if you do.
