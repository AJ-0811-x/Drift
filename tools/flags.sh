# For every build that you give to others:  . tools/flags.sh  before cargo (Git Bash). It replaces the flags of .cargo/config.toml, so both are in here.
#   crt-static: a fresh Windows has no VCRUNTIME140.dll.   remap: Rust writes the paths of its packages into the program, with the account of the builder.
# From Rust 1.101 on "trim-paths" in Cargo.toml does the second one.
# Encoded, with a sign between the flags that no path can hold: an account name may have a space.
unset RUSTFLAGS
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$USERPROFILE=~"$'\x1f'"-C"$'\x1f'"target-feature=+crt-static"
