
fn create_config(channel, defconfig, linuxconfig, images) {
	let common = cmd([
		"riji", "create_config", channel, defconfig, linuxconfig
	]);
	common.dir("./../common-headless");
	common.execute();

	let buildroot = fs::read("./buildroot.config");
	fs::append(defconfig, "\n" + buildroot);

	let linux = fs::read("./linux.config");
	fs::append(linuxconfig, "\n" + linux);

	// need to add the image.toml
	let image = images + "/image.toml";
	let image_str = fs::read("./../../package.toml");
	fs::write(image, [
		"name = \"image-pi5-headless\"",
		"board = \"pi5-headless\"",
		"arch = \"Arm64\"",
		"single-arch = \"Arm64\"",
		"",
		image_str
	]);

	fs::copy("./genimage-rpi.cfg", images + "/");
	fs::copy("./config.txt", images + "/config.templ");
	fs::copy("./cmdline.txt", images + "/cmdline.templ");

	// the device trees which belong on the boot partition
	fs::write(
		images + "/using_rpi",
		"bcm2712-rpi-5-b.dtb bcm2712d0-rpi-5-b.dtb"
	);
}

fn apply_patch(channel, buildroot) {
	let common = cmd([
		"riji", "apply_patch", channel, buildroot
	]);
	common.dir("./../common-headless");
	common.execute();
}

fn create_image(channel, images, buildroot) {
	let common = cmd([
		"riji", "create_image", images, buildroot
	]);
	common.dir("./../common-headless");
	common.execute();
}
