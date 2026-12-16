#!/usr/bin/env bash
# Keep unrelated runner repositories out of both index lookup and package selection.
set -euo pipefail

sources=/etc/apt/sources.list.d/ubuntu.sources
if [[ ! -s $sources ]]; then
  echo "Missing Ubuntu package sources: $sources" >&2
  exit 1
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
