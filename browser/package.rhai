fn build(arch, channel) {
	let build = cmd(["./build.sh", lowercase(arch)]);
	build.execute();
}

// the publisher passes the host channel, Electron doesn't need it
fn build(arch, channel, hostChannel) {
	build(arch, channel);
}

fn pack(dest, arch, channel) {
	fs::copy(
		"./output/" + lowercase(arch) + "/chromium",
		dest + "/../"
	);
}
