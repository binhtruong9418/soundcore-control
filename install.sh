#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

prefix="${PREFIX:-$HOME/.local}"
config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
binary_path="$prefix/bin/soundcore-control"
desktop_path="$prefix/share/applications/soundcore-control.desktop"
icon_path="$prefix/share/icons/hicolor/scalable/apps/soundcore-control.svg"
service_path="$config_home/systemd/user/soundcore-control.service"

refresh_caches() {
	gtk-update-icon-cache -f -t "$prefix/share/icons/hicolor" >/dev/null 2>&1 || true
	update-desktop-database "$prefix/share/applications" >/dev/null 2>&1 || true
}

stop_running_daemon() {
	gdbus call --session \
		--dest io.github.binhtruong9418.SoundcoreControl \
		--object-path /io/github/binhtruong9418/SoundcoreControl \
		--method io.github.binhtruong9418.SoundcoreControl1.Quit >/dev/null 2>&1 || true
}

install_app() {
	cargo build --release --locked

	install -Dm755 target/release/soundcore-control "$binary_path"
	install -Dm644 packaging/soundcore-control.svg "$icon_path"
	mkdir -p "$(dirname "$desktop_path")"
	sed "s|^Exec=soundcore-control$|Exec=$binary_path|" packaging/soundcore-control.desktop >"$desktop_path"
	chmod 644 "$desktop_path"
	refresh_caches

	if command -v systemctl >/dev/null 2>&1; then
		mkdir -p "$(dirname "$service_path")"
		sed "s|@EXEC@|$binary_path|g" packaging/soundcore-control.service >"$service_path"
		chmod 644 "$service_path"
		systemctl --user daemon-reload
		systemctl --user enable soundcore-control.service >/dev/null
		stop_running_daemon
		systemctl --user restart soundcore-control.service
		printf 'Installed Soundcore Control. The tray service starts with every login.\n'
	else
		stop_running_daemon
		printf 'Installed Soundcore Control. systemd not found: start the tray with `soundcore-control daemon`.\n'
	fi
}

uninstall_app() {
	if command -v systemctl >/dev/null 2>&1 && [ -f "$service_path" ]; then
		systemctl --user disable --now soundcore-control.service >/dev/null 2>&1 || true
		rm -f "$service_path"
		systemctl --user daemon-reload
	fi
	stop_running_daemon
	rm -f "$binary_path" "$desktop_path" "$icon_path"
	refresh_caches
	printf 'Uninstalled Soundcore Control. Saved custom EQ profiles stay in %s.\n' \
		"${XDG_DATA_HOME:-$HOME/.local/share}/soundcore-control"
}

case "${1:-install}" in
install) install_app ;;
uninstall) uninstall_app ;;
*)
	printf 'Usage: %s [install|uninstall]\n' "$0" >&2
	exit 2
	;;
esac
