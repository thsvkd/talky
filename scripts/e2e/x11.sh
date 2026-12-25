#!/usr/bin/env bash
# Run as the e2e user after setup.sh: starts an X11 desktop, a virtual
# microphone, the fake server and the installed app, then keeps running.
set -euo pipefail
dir=$(cd "$(dirname "$0")" && pwd)
export DISPLAY=:99 XDG_RUNTIME_DIR=/tmp/e2e-run
mkdir -p "$XDG_RUNTIME_DIR" /tmp/e2e
chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1280x900x24 >/tmp/e2e/xvfb.log 2>&1 &
sleep 1
eval "$(dbus-launch --sh-syntax)"
openbox >/tmp/e2e/openbox.log 2>&1 &
pulseaudio --daemonize=yes --exit-idle-time=-1
pactl load-module module-null-sink sink_name=voice >/dev/null
pactl load-module module-null-sink sink_name=speaker >/dev/null
pactl load-module module-remap-source master=voice.monitor source_name=mic >/dev/null
pactl set-default-source mic
pactl set-default-sink speaker
espeak-ng -s 130 -w /tmp/e2e/speech.wav "one two three four five six seven eight nine ten"
python3 "$dir/fake_server.py" 8765 >/tmp/e2e/server.log 2>&1 &
env | grep -E '^(DISPLAY|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS)=' >/tmp/e2e/env
talky >/tmp/e2e/talky.log 2>&1 &
sleep infinity
