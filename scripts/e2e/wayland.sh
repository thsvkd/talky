#!/usr/bin/env bash
# Run as the e2e user after setup.sh (plus labwc, xwayland, foot, wtype,
# wl-clipboard): dictate into a native Wayland terminal on a headless labwc.
set -u
dir=$(cd "$(dirname "$0")" && pwd)
export XDG_RUNTIME_DIR=/tmp/e2e-wl
mkdir -p "$XDG_RUNTIME_DIR" /tmp/e2e-w
chmod 700 "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
eval "$(dbus-launch --sh-syntax)"
labwc >/tmp/e2e-w/labwc.log 2>&1 &
sleep 3
export WAYLAND_DISPLAY=$(cd "$XDG_RUNTIME_DIR" && ls | grep -m1 '^wayland-[0-9]*$')
export DISPLAY=$(grep -o -m1 'DISPLAY=:[0-9]*' /tmp/e2e-w/labwc.log | cut -d= -f2)
[ -n "$DISPLAY" ] || export DISPLAY=:0
pulseaudio --daemonize=yes --exit-idle-time=-1
pactl load-module module-null-sink sink_name=voice >/dev/null
pactl load-module module-null-sink sink_name=speaker >/dev/null
pactl load-module module-remap-source master=voice.monitor source_name=mic >/dev/null
pactl set-default-source mic
pactl set-default-sink speaker
espeak-ng -s 130 -w /tmp/e2e-w/speech.wav "one two three four five six seven eight nine ten"
python3 "$dir/fake_server.py" 8765 >/tmp/e2e-w/server.log 2>&1 &
# The X11 run leaves a configured profile behind in the same home directory.
talky >/tmp/e2e-w/talky.log 2>&1 &
sleep 8
echo "wayland=$WAYLAND_DISPLAY x=$DISPLAY"
printf previous-clip | wl-copy
rm -f /tmp/e2e-w/typed.txt
foot -T target sh -c 'cat > /tmp/e2e-w/typed.txt' >/tmp/e2e-w/foot.log 2>&1 &
sleep 3
talky --toggle
sleep 1
paplay -d voice /tmp/e2e-w/speech.wav
sleep 0.6
talky --toggle
sleep 6
echo "clipboard after=[$(wl-paste -n 2>/dev/null)]"
wtype -k Return -M ctrl -k d -m ctrl
sleep 1
echo "typed=[$(cat -v /tmp/e2e-w/typed.txt 2>/dev/null)]"
cat /tmp/e2e-w/server.log
grep -i -E "panic|error" /tmp/e2e-w/talky.log | grep -v -E "ALSA|jack|MESA|EGL" | head
pkill -x talky; pkill -x labwc; pkill -f fake_server.py; pulseaudio --kill
