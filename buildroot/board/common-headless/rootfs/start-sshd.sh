#!/bin/sh
# Starts sshd (Debug images). The password of `user` is public, it only works
# until the device has an ssh key (`ssh-keys` in the product file or
# ssh-copy-id and a restart). Only a key sshd accepts counts, else nobody could
# log in anymore: a plain public key (lines with options don't count), in a file
# only its owner can change.
home=/home/user
keys=$home/.ssh/authorized_keys
types='ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp(256|384|521)|sk-(ssh-ed25519|ecdsa-sha2-nistp256)@openssh\.com'

has_key() {
	[ -f "$keys" ] || return 1
	# the same check as StrictModes of sshd
	for path in "$home" "$home/.ssh" "$keys"; do
		case "$(stat -L -c '%A %U' "$path")" in
			?????-??-?" user" | ?????-??-?" root") ;;
			*)
				echo "ssh keys ignored, wrong owner or mode: $path"
				return 1
				;;
		esac
	done
	grep -E "^($types) " "$keys" | ssh-keygen -lf - > /dev/null 2>&1
}

if has_key; then
	echo "ssh key found, password login is off"
	set -- -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no
else
	echo "no usable ssh key, password login is on"
fi
exec /usr/sbin/sshd -D -e "$@"
