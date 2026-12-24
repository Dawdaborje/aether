// Runs on Aether Edge, never here: `device` exists only there.
fn read(device, input) {
    let conn = device.connect(8728);
    conn.write(input.hello.to_blob());
    #{ answer: conn.read(5).as_string() }
}
