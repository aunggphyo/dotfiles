-- Run each startup list through one short-lived native launcher.
-- Tables are argv; strings retain the shell syntax of user startup entries.
local function quote(s)
  return "'" .. tostring(s):gsub("'", "'\\''") .. "'"
end

local function launch(commands, group)
  local argv = { quote((os.getenv("HOME") or "") .. "/.local/bin/arch"), "__session-start", group }
  for _, cmd in ipairs(commands) do
    if type(cmd) == "table" then
      table.insert(argv, tostring(#cmd))
      for _, arg in ipairs(cmd) do table.insert(argv, quote(arg)) end
    else
      table.insert(argv, "0")
      table.insert(argv, quote(cmd))
    end
  end
  local line = table.concat(argv, " ")
  if hl and hl.exec_cmd then hl.exec_cmd(line) else os.execute(line .. " &") end
end

return {
  launch = launch,
  exec_once = function(cmd) launch({cmd}, "user") end,
}
