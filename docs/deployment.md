# Run your own server

The app needs a signaling server to find other devices, and a TURN server for devices that cannot reach each other directly. `deploy/` has both, together with a proxy that takes care of the TLS certificate.

## Requirements

- A Linux server with a public IPv4 address, Docker and Docker Compose
- A domain that points to this address
- These ports open in the firewall:

| Port | For |
|---|---|
| 80, 443 TCP | Signaling, certificate |
| 3478 TCP and UDP | STUN and TURN |
| 49160–49560 UDP | Relayed sessions |

A relayed session uses the bandwidth of the server twice, in and out.

## Start

```bash
cd deploy
cp .env.example .env     # then fill it in
docker compose up -d --build
curl https://rd.example.com/health     # ok
```

In the app, open Settings and enter `wss://rd.example.com` as the server. For installers that use it from the start, set `VITE_SIGNALING_URL` when building.

## Check the relay

Start the app on both devices with the environment variable `RD_RELAY_ONLY=1`. It then connects through TURN or not at all.

If the server is behind NAT itself, such as on some cloud providers, `RD_PUBLIC_IP` has to be written as `public-address/private-address`.

## Look after it

- `docker compose ps` shows whether the signaling server is healthy. All services start again after a crash or a restart of the server. Nothing sends an alert yet: let a monitoring service request `/health`.
- `docker compose logs signaling`
- Figures for Prometheus are at `/metrics` of the signaling container. The proxy does not make them public.
- Update: `git pull && docker compose pull --ignore-buildable && docker compose up -d --build`. Running sessions continue, since they do not depend on the signaling server. Relayed sessions reconnect if the TURN server restarts.
- There is nothing to back up except `.env`.

## Settings of the signaling server

| Variable | Default | |
|---|---|---|
| `RD_BIND` | `0.0.0.0:3030` | Address to listen on |
| `RD_TRUST_PROXY` | `false` | Take the address of clients from `X-Forwarded-For`. Only behind a proxy, or clients can avoid the limits. |
| `RD_MAX_CONNECTIONS_PER_IP` | `200` | Devices online behind one address |
| `RD_STUN_URLS` | | Such as `stun:rd.example.com:3478`, separated by commas |
| `RD_TURN_URLS` | | Such as `turn:rd.example.com:3478` |
| `RD_TURN_SECRET` | | `static-auth-secret` of coturn; required with `RD_TURN_URLS` |

All devices are registered in the memory of one process, so run only one signaling server for a domain.
