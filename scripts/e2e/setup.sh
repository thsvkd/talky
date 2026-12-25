#!/usr/bin/env bash
# Run as root in a disposable Debian or Ubuntu container: installs the built
# package and a virtual desktop to drive it. usage: setup.sh talky.deb
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq "$(realpath "$1")" \
  xvfb xauth openbox xdotool xterm x11-utils imagemagick dbus-x11 pulseaudio pulseaudio-utils \
  libasound2-plugins python3 espeak-ng procps fonts-noto-cjk >/dev/null
printf 'pcm.!default { type pulse }\nctl.!default { type pulse }\n' >/etc/asound.conf
id e2e >/dev/null 2>&1 || useradd -m e2e
