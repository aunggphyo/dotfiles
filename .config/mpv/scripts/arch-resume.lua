-- Native watch-later owns both the filename and the saved position.
local mp = require 'mp'
local flag = mp.get_property_bool
local number = mp.get_property_number
local current, periodic, settled

local function stop_timers()
    if periodic then periodic:kill(); periodic = nil end
    if settled then settled:kill(); settled = nil end
end

local function forget()
    mp.commandv('no-osd', 'delete-watch-later-config', current.path)
    current.last = nil
end

local function checkpoint()
    if not current or not current.started or current.seeking or flag('seeking')
        or flag('eof-reached') or not flag('save-position-on-quit')
        or not flag('seekable') or mp.get_property('path') ~= current.path then return end
    local pos, duration = number('time-pos'), number('duration')
    if not (pos and duration and pos >= 0 and pos < duration and duration < math.huge) then return end
    if current.last and math.abs(pos - current.last) < 0.1 then return end
    if pos < 0.1 and not current.last then return end
    if mp.commandv('no-osd', 'write-watch-later-config') then current.last = pos end
end

local function schedule()
    if not current or not current.started then return end
    if flag('pause') or flag('eof-reached') then
        if periodic then periodic:kill(); periodic = nil end
    elseif not periodic then
        periodic = mp.add_periodic_timer(10, checkpoint)
    end
end

mp.register_event('file-loaded', function()
    stop_timers()
    current = nil
    local duration = number('duration')
    if not flag('seekable') or not (duration and duration > 0 and duration < math.huge) then
        -- Suppress mpv's own quit write for this item only.
        mp.set_property_bool('file-local-options/save-position-on-quit', false)
        return
    end
    if flag('save-position-on-quit') then current = {path = mp.get_property('path')} end
end)

mp.register_event('seek', function()
    if not current then return end
    current.seeking = true
    if settled then settled:kill(); settled = nil end
end)

mp.register_event('playback-restart', function()
    if not current or flag('seeking') or flag('eof-reached') then return end
    local first, sought = not current.started, current.seeking
    current.started, current.seeking = true, false
    if first then
        -- mpv consumes the old record on resume. Protect it against another crash.
        checkpoint()
    elseif sought then
        settled = mp.add_timeout(0.25, function()
            settled = nil
            checkpoint()
        end)
    end
    schedule()
end)

mp.observe_property('pause', 'bool', function(_, paused)
    if paused then checkpoint() end
    schedule()
end)

mp.observe_property('eof-reached', 'bool', function(_, eof)
    if current and eof and flag('eof-reached') then
        stop_timers()
        forget()
    end
end)

mp.add_hook('on_unload', 50, function()
    stop_timers()
    if not current then return end
    -- Native quit and loadfile replacement save before this hook. Playlist
    -- navigation still exposes the outgoing decoder and the new selection.
    if flag('eof-reached') or not flag('save-position-on-quit') then
        forget()
    elseif number('playlist-pos') ~= number('playlist-playing-pos') then
        checkpoint()
    end
    current = nil
end)
