# Quickstart: verify the Docker image

Prerequisites: Docker (client and server). Do not call a real upstream API; every check
uses `/healthz` or a bad configuration.

## Build

```bash
time docker build -t opp:004-local .
docker image ls opp:004-local
```

Expected: the build succeeds; record the time and the image size.

## Inspect

```bash
docker image inspect opp:004-local --format 'user={{.Config.User}} entrypoint={{.Config.Entrypoint}} env={{.Config.Env}} ports={{.Config.ExposedPorts}}'
```

Expected: user `65532` (or `nonroot`), entrypoint `["/usr/local/bin/opp"]`, env includes
`OPP_BIND=0.0.0.0:8080` and `OPP_LOG_LEVEL=info`, exposed port `8080/tcp`, and no
healthcheck.

## File list

```bash
cid=$(docker create opp:004-local)
docker export "$cid" | tar -t > /tmp/opp-files.txt
docker rm "$cid"
grep -E 'usr/local/bin/opp|etc/ssl/certs/ca-certificates.crt' /tmp/opp-files.txt
grep -E 'Cargo.toml|target/|specs/|\.git' /tmp/opp-files.txt && echo "unexpected" || echo "clean"
```

Expected: `usr/local/bin/opp` and `etc/ssl/certs/ca-certificates.crt` are present; no
source, specs, `.git`, `Cargo.toml` or `target/`.

## Hardened run

```bash
docker rm -f opp-acc 2>/dev/null
docker run -d --name opp-acc --read-only --cap-drop=ALL \
  --security-opt=no-new-privileges -p 127.0.0.1:18080:8080 opp:004-local
sleep 1
curl -sS http://127.0.0.1:18080/healthz   # {"status":"ok"}
docker logs opp-acc                       # startup, non-loopback warning, and one
                                          # request line for the /healthz probe
```

## SIGTERM

```bash
docker stop opp-acc
docker inspect opp-acc --format '{{.State.ExitCode}}'   # 0
docker rm opp-acc
```

## Bad configuration

```bash
docker run --rm -e OPP_LOG_LEVEL=loud opp:004-local; echo "exit=$?"
```

Expected: exit 2 and stderr names `OPP_LOG_LEVEL` without printing the value.

## Workspace checks

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
