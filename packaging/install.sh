#!/bin/sh
# Installs Epure for the current user, from the folder this script is in.
#
#   ./install.sh            the CLAP plugin, into ~/.clap
#   ./install.sh vst3       the VST3 plugin, into ~/.vst3
#   ./install.sh uninstall  removes both
#
# Install only one of the two formats, or the host will list the plugin twice.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
clap_dir="$HOME/.clap"
vst3_dir="$HOME/.vst3"

case "${1:-clap}" in
clap)
    [ -e "$here/Epure.clap" ] || { echo "Epure.clap is not next to this script." >&2; exit 1; }
    mkdir -p "$clap_dir"
    rm -rf "$clap_dir/Epure.clap"
    cp -R "$here/Epure.clap" "$clap_dir/"
    echo "Installed $clap_dir/Epure.clap"
    [ -e "$vst3_dir/Epure.vst3" ] && echo "Note: $vst3_dir/Epure.vst3 is installed too, the host may list the plugin twice."
    echo "Now rescan the plugins in your host."
    ;;
vst3)
    [ -e "$here/Epure.vst3" ] || { echo "Epure.vst3 is not next to this script." >&2; exit 1; }
    mkdir -p "$vst3_dir"
    rm -rf "$vst3_dir/Epure.vst3"
    cp -R "$here/Epure.vst3" "$vst3_dir/"
    echo "Installed $vst3_dir/Epure.vst3"
    [ -e "$clap_dir/Epure.clap" ] && echo "Note: $clap_dir/Epure.clap is installed too, the host may list the plugin twice."
    echo "Now rescan the plugins in your host."
    ;;
uninstall)
    rm -rf "$clap_dir/Epure.clap" "$vst3_dir/Epure.vst3"
    echo "Removed Epure from $clap_dir and $vst3_dir"
    ;;
*)
    echo "Usage: $0 [clap|vst3|uninstall]" >&2
    exit 2
    ;;
esac
