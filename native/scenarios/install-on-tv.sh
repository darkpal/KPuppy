#!/usr/bin/env bash
# Installs a com.kpuppy.native IPK on the TV over root SSH and deletes the
# uploaded copy. Usage: TV=<address> [KEY=<ssh key>] install-on-tv.sh <ipk>
#
# Verified on an LG OLED55GX3LA (webOS 5.4.1) with Homebrew Channel's SSH
# server: ares-install fails there ("Unable to exec" right after uploading),
# so this calls the install service directly. luna-send needs stdin from
# /dev/null in a non-interactive SSH session, or it exits without a reply.
set -euo pipefail
IPK=${1:?usage: TV=<address> install-on-tv.sh <ipk>}
TV=${TV:?set TV to the address of the TV}
KEY=${KEY:-$HOME/.ssh/id_ed25519}
case "$(basename "$IPK")" in com.kpuppy.native_*_arm.ipk) ;; *) echo "not a com.kpuppy.native package" >&2; exit 2;; esac
S="ssh -i $KEY -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=10 root@$TV"
T=/media/developer/temp/$(basename "$IPK")
$S "luna-send -n 1 luna://com.webos.applicationManager/closeByAppId '{\"id\":\"com.kpuppy.native\"}' </dev/null >/dev/null; mkdir -p /media/developer/temp"
scp -q -i "$KEY" -o IdentitiesOnly=yes -o BatchMode=yes "$IPK" "root@$TV:$T"
# The install service streams status replies; 30 is the last one a
# successful install reported. Wait for it (or an error) on the TV, then end
# luna-send and remove the temporary files.
$S "L=/tmp/kpuppy-native-install.log
luna-send-pub -n 40 luna://com.webos.appInstallService/dev/install '{\"id\":\"com.kpuppy.native\",\"ipkUrl\":\"$T\",\"subscribe\":true}' </dev/null >\$L 2>&1 &
P=\$!; i=0; result=timeout
while [ \$i -lt 120 ]; do
  if grep -q '\"statusValue\":30' \$L; then result=installed; break; fi
  if grep -q 'errorText' \$L; then result=\$(grep -o '\"errorText\":\"[^\"]*\"' \$L | head -1); break; fi
  sleep 1; i=\$((i+1))
done
kill \$P 2>/dev/null; rm -f \$L '$T'; echo \$result
sha256sum /media/developer/apps/usr/palm/applications/com.kpuppy.native/kpuppy-native | cut -c1-16"
