# Sourced by both build wrappers before Cargo starts. Resolve once so a build
# crossing a nightly publication uses the same compiler on the host and in Docker.
nightly_date=$(curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
    --max-time 30 --max-filesize 32 --header 'Cache-Control: no-cache' \
    https://static.rust-lang.org/dist/channel-rust-nightly-date.txt)
case "$nightly_date" in
    [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]) ;;
    *) echo 'Invalid Rust nightly publication date' >&2; exit 1 ;;
esac
export CYHDEV_BUILD_TOOLCHAIN="nightly-$nightly_date"
export RUSTUP_TOOLCHAIN="$CYHDEV_BUILD_TOOLCHAIN"
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update
