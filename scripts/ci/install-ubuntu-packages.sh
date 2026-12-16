#!/usr/bin/env bash
# Keep unrelated runner repositories out of both index lookup and package selection.
set -euo pipefail

sources=/etc/apt/sources.list.d/ubuntu.sources
if [[ ! -s $sources ]]; then
  echo "Missing Ubuntu package sources: $sources" >&2
  exit 1
fi

# Playwright runs apt-get via sudo, which drops per-process APT_CONFIG.
# Only configure a disposable GitHub runner, never a developer or self-hosted machine.
if [[ $# == 1 && $1 == --configure-runner ]]; then
  if [[ ${RUNNER_ENVIRONMENT:-} != github-hosted || ${GITHUB_ACTIONS:-} != true ]]; then
    echo "Expected a GitHub-hosted runner" >&2
    exit 1
  fi
  config=/etc/apt/apt.conf.d/99commonthing-ubuntu
  sudo tee "$config" > /dev/null << EOF
Dir::Etc::sourcelist "$sources";
Dir::Etc::sourceparts "-";
APT::Get::List-Cleanup "false";
APT::Update::Error-Mode "any";
EOF
  active=$(sudo apt-config shell list Dir::Etc::sourcelist parts Dir::Etc::sourceparts)
  printf '%s\n' "$active"
  [[ $active == "list='$sources'"$'\n'"parts='-'" ]]
  exit 0
fi

for package in "$@"; do
  if [[ ! $package =~ ^[a-z0-9][a-z0-9+.-]+$ ]]; then
    echo "Expected an Ubuntu package name" >&2
    exit 2
  fi
done

apt_options=(
  -o "Dir::Etc::sourcelist=$sources"
  -o Dir::Etc::sourceparts=-
  -o APT::Get::List-Cleanup=false
)
sudo apt-get "${apt_options[@]}" update --error-on=any -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get "${apt_options[@]}" install -y --no-install-recommends "$@"
