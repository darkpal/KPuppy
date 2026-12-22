#!/bin/bash
# Lets KPuppy Native use the TV's speech recognition (src/voice.rs), or takes
# the right away. The TV keeps such rights in files that its own installer
# writes for every app; an app installed in developer mode gets only the
# public ones. This adds three files of KPuppy Native's own beside those of
# the installed apps. No file of another app or of the system is changed, and
# no other app gets the right.
#
#   TV=<address> KEY=<root key> scripts/voice-rights.sh apply | check | remove
#
# The right: two methods of com.webos.service.voiceconductor that listen and
# stop listening, and one that lists the languages.
set -euo pipefail
: "${TV:?the TV\'s address}" "${KEY:?the root SSH key}"
case "${1:-}" in apply | check | remove) ;; *) sed -n '2,14p' "$0"; exit 2 ;; esac

ssh -i "$KEY" -o BatchMode=yes -o ConnectTimeout=8 "root@$TV" sh -s "$1" <<'TV'
set -eu
dir=/var/luna-service2
name=com.kpuppy.native.voice
api=$dir/api-permissions.d/$name.api.json
client=$dir/client-permissions.d/$name.app.json
manifest=$dir/manifests.d/$name.json
case "$1" in
apply)
    [ -d $dir/manifests.d ] || { echo "no $dir on this TV"; exit 1; }
    s=com.webos.service.voiceconductor
    printf '{"kpuppy.voice":["%s","%s","%s"]}\n' $s/system/recognizeVoiceWithDetails \
        $s/system/getSupportedLanguages $s/cancelRecognition > $api
    printf '{"com.kpuppy.native":["kpuppy.voice"]}\n' > $client
    printf '{"id":"%s","version":"1.0.0","apiPermissionFiles":["%s"],"clientPermissionFiles":["%s"]}\n' \
        $name $api $client > $manifest
    chmod 644 $api $client $manifest
    ls-control scan-volatile-dirs
    ;;
remove)
    rm -f $manifest $client $api
    ls-control scan-volatile-dirs
    ;;
esac
for f in $manifest $client $api; do
    if [ -f $f ]; then echo "$f"; cat $f; else echo "no $f"; fi
done
TV
