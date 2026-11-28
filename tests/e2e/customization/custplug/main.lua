-- custplug has no functions of its own; the file is here so the plugin loads for the record API.
function ping(input)
    return { pong = true }
end
