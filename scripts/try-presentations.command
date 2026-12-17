#!/bin/zsh
# Finder entry point for the isolated developer trial. No install, model
# download, microphone, Keynote launch or provider call at startup.
emulate -L zsh
set -eu
cd -- "${0:A:h:h}"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
for runtime in "$(command -v node || true)" "$HOME/.nvm/versions/node"/v*/bin/node(NOn); do
  [[ -x "$runtime" ]] || continue
  if "$runtime" -e 'const [a,b]=process.versions.node.split(".").map(Number);process.exit(a>22||(a===22&&b>=19)?0:1)'; then
    export PATH="${runtime:h}:$PATH"
    if [[ "${1-}" == --check ]]; then
      "$runtime" --check benchmarks/presentation/run.mjs
      "$runtime" --version
      exit 0
    fi
    exec "$runtime" benchmarks/presentation/run.mjs --interactive --live
  fi
done
echo "Install Node 22.19 or newer. See benchmarks/presentation/README.md for setup." >&2
exit 1
