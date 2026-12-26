
fn create_config(channel, defconfig, linuxconfig, images) {
	let common = cmd([
		"riji", "create_config", channel, defconfig, linuxconfig
	]);
	common.dir("./../common");
	common.execute();

	let buildroot = fs::read("./buildroot.config");
	fs::append(defconfig, "\n" + buildroot);

	let linux = fs::read("./linux.config");
	fs::append(linuxconfig, "\n" + linux);

	// need to add the image.toml
	let image = images + "/image.toml";
	let image_str = fs::read("./../../package.toml");
	fs::write(image, [
		"name = \"image-pi4\"",
		"board = \"pi4\"",
		"arch = \"Arm64\"",
		"single-arch = \"Arm64\"",
		"",
		image_str
	]);

	fs::copy("./genimage-rpi.cfg", images + "/");
	fs::copy("./config.txt", images + "/config.templ");

	let cmdline = fs::read("./cmdline.txt").trim();
	if channel == "Debug" {
		// boot messages on the display, the last console gets the ones of
		// systemd too
		cmdline += " console=tty1";
	}
	fs::write(images + "/cmdline.templ", cmdline + "\n");

	// the device tree which belongs on the boot partition
	fs::write(images + "/using_rpi", "bcm2711-rpi-4-b.dtb");
}

fn apply_patch(channel, buildroot) {
	let common = cmd([
		"riji", "apply_patch", channel, buildroot
	]);
	common.dir("./../common");
	common.execute();
}

fn create_image(channel, images, buildroot) {
	let common = cmd([
		"riji", "create_image", images, buildroot
	]);
	common.dir("./../common-headless");
	common.execute();
}
