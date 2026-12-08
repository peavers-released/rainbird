# Forwarded headers for the API. Host matters: the API's same-origin check
# compares the browser's Origin with it.
proxy_set_header Host              $host;
proxy_set_header X-Real-IP         $remote_addr;
proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
proxy_set_header X-Forwarded-Host  $host;
proxy_http_version 1.1;
# A reading is a few requests to a slow module, with retries while it is busy;
# changing a program is up to 28, about a second each.
proxy_read_timeout 120s;
