## Unreleased
- Debug: ssh accepts the public password only until the device has an ssh key
  in `/home/user/.ssh/authorized_keys`, this includes devices which already
  have one
- `ssh-keys` in a product file puts them on the image
- new board `pi5-headless` (Raspberry Pi 5), booted by the firmware without
  u-boot, with wifi, spi and the camera drivers
- `user` can use `/dev/spidev*`
- board `pi4`: kernel 6.12, booted by the firmware without u-boot like the Pi 5,
  which loads the overlay of the connected touch display (7" or Touch
  Display 2). Devices with an older `pi4` image can't update to it, they need
  to be installed again; `pi4-headless` still uses u-boot
- iron-compositor: uses the gpu which has a display output (on the Pi 4 the 3D
  core is a device of its own), waits up to 10s for its driver and prefers a
  DSI display over HDMI

## 2026.12.6
- iron-compositor: a touch which goes down within 10px of a screen border is
  ignored (no down for the app, no display wake up), the phantom touches of the
  eGalax controllers are always at the very edge (bottom corners); it becomes a
  real touch once it moves more than 40px in (the phantoms jitter a few px).
  The minute summary counts them as `edge ignored`

## 2026.12.5
- iron-compositor: a touch without any motion for 30s is stuck (the eGalax
  controllers lose releases), the app gets it cancelled and the rest of that
  touch is ignored, logged as `touch: slot N down for Ns without motion`
- iron-compositor: the touch summary with the fingers still down repeats every
  minute while a finger is stuck (was once an hour), for the lvgd touch test

## 2026.12.4
- 2026.12.1 to 2026.12.3 were only test builds on two devices
- first image from master, requires image 2026.11.2 so devices completed the
  partition migration (#22) on the lts line first
- replace weston with our own compositor iron-compositor (weston stays in
  the image for weston-screenshooter only)
- requires service 1.2.9, which keeps running while the compositor restarts
- update to buildroot 2026.02.3
- update weston to 16.0.0
- rootfs 600M (was 500M), the Debug rootfs was full
- installer: lock the new disk against udev while writing it
- iron-compositor: chromium finds the gpu (linux-dmabuf v4 main device, Mesa 26
  has no wl_drm), input devices are added at start, chromium's buffer is
  scanned out directly, a mouse cursor is drawn
- iron-compositor: no buffer leak and no half drawn frames without a gpu
  (VirtualBox VMSVGA without 3D)

## 2026.11.2
- same as 2026.11.1, the second image update completes the partition
  migration of older devices (merges the old roots into root a, #22)

## 2026.11.1
- update to buildroot 2025.02.18
- new installs: boot partition 128M, root partitions 1.5GiB (#22)
- requires service 1.2.8, which migrates older devices to 1000MiB root
  partitions (#22)
- install_on: wait for udev before formatting the data partition, refuse
  disks and install images which don't fit

## 2025.9.1
- fix startup.nsh file being wrong
- add rtl8188eu support
- disable DNSEC (since it causes issues with rtl8188eu)
- update to buildroot 2025.02.6
- increase rootfs build size
- bootloader and bootloader configs are now getting updated
- allow the user to access the journal logs
- hardware fix gpe07 is now less strict
- make journal persistent
- generate a machine id (/etc/machine-id)
- fix state/updates might not always be written fully to disk
- enable weston screenshooter
- add weston mouse_click api

## 2022.12.1
- add wifi support (drivers, NetworkManager configuration)
- update to buildroot 2022.02.8
