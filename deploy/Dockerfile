# The signaling server. Build from the repository root:
#   docker build -f deploy/Dockerfile -t rd-signaling .
FROM rust:1.92-slim-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p rd-signaling

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/rd-signaling /rd-signaling
EXPOSE 3030
HEALTHCHECK --interval=30s --timeout=5s CMD ["/rd-signaling", "--check"]
ENTRYPOINT ["/rd-signaling"]
