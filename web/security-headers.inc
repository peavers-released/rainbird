# Security headers for the documents nginx serves itself. Not on /api/.
#
# Nothing third-party: fonts ship in the bundle. No HSTS: the app is
# served over plain http on the home network. `always` keeps these on error
# pages too, which are still HTML.
add_header Content-Security-Policy "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'" always;
add_header X-Frame-Options "DENY" always;
add_header X-Content-Type-Options "nosniff" always;
add_header Referrer-Policy "same-origin" always;
add_header X-Robots-Tag "noindex, nofollow" always;
