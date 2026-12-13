# Build from the repository root. The shared mbr-* crates come from the
# private mbround18-shared repo, so a GitHub token is passed as a secret:
#   GH_TOKEN="$(gh auth token)" docker build --secret id=gh_token,env=GH_TOKEN \
#     -f apps/wikijs3-sync/Dockerfile -t wikijs3-sync .

FROM lukemathwalker/cargo-chef:latest-rust-1 AS chef
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
# The token is visible to this one step as an env var and git reads it through
# an inline credential helper. Nothing is written to a layer.
RUN --mount=type=secret,id=gh_token,env=GH_TOKEN,required=true \
    CARGO_NET_GIT_FETCH_WITH_CLI=true \
    GIT_CONFIG_COUNT=1 \
    GIT_CONFIG_KEY_0=credential.https://github.com.helper \
    GIT_CONFIG_VALUE_0='!f() { echo username=x-access-token; echo "password=$GH_TOKEN"; }; f' \
    cargo chef cook --release --package wikijs3-sync --recipe-path recipe.json
COPY . .
RUN cargo build --release --package wikijs3-sync --bin wikijs3-sync

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=builder /src/target/release/wikijs3-sync /usr/local/bin/wikijs3-sync
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/wikijs3-sync"]
