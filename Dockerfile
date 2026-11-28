# Runtime image only. It packages a prebuilt static binary and, in the default
# target, the exported web UI; no compiler, package manager or shell is
# included. Build both on the host first with `make static`.
#
# Targets:
#   server  the binary alone; the UI is served elsewhere.
#   bundle  the binary plus the UI on one port, for Docker Compose (default).

# A CA bundle so TLS to storage providers works from a scratch image.
FROM alpine:3.20 AS certs
RUN apk add --no-cache ca-certificates && mkdir -p /data

FROM scratch AS server

COPY --from=certs /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY target/s3m-app /s3m-app
# Generated secrets live here; a fresh named volume copies this ownership.
COPY --from=certs --chown=65532:65532 /data /data

ENV S3M_SERVER__HOST=0.0.0.0 \
    S3M_SERVER__PORT=8080

EXPOSE 8080
# A numeric user needs no /etc/passwd in a scratch image. The data volume
# must be writable by it for generated secrets.
USER 65532:65532
ENTRYPOINT ["/s3m-app"]

FROM server AS bundle

COPY web-ui/out /web
ENV S3M_WEB_DIR=/web
