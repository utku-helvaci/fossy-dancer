-- Run by REAPER as it starts: a track with eight chords, and Fossy Dancer on it.
local folder = reaper.GetResourcePath()
local function log(text)
  local file = io.open(folder .. "/try.log", "a")
  file:write(text .. "\n")
  file:close()
end
reaper.InsertTrackAtIndex(0, true)
local track = reaper.GetTrack(0, 0)
local item = reaper.CreateNewMIDIItemInProj(track, 0, 16, false)
local take = reaper.GetActiveTake(item)
local chords = { { 60, 64, 67 }, { 57, 60, 64 }, { 62, 65, 69, 72 }, { 55, 59, 62, 65 }, { 60, 64, 67, 71 }, { 65, 69, 72 }, { 64, 67, 71 }, { 55, 59, 62, 65 } }
for bar, notes in ipairs(chords) do
  for _, note in ipairs(notes) do
    local from = reaper.MIDI_GetPPQPosFromProjTime(take, (bar - 1) * 2)
    local to = reaper.MIDI_GetPPQPosFromProjTime(take, bar * 2 - 0.1)
    reaper.MIDI_InsertNote(take, false, false, from, to, 0, note, 100, true)
  end
end
reaper.MIDI_Sort(take)
local fx = reaper.TrackFX_AddByName(track, "VST3:Fossy Dancer", false, -1)
log("effect number " .. fx)
for i = 0, reaper.TrackFX_GetNumParams(track, fx) - 1 do
  local _, name = reaper.TrackFX_GetParamName(track, fx, i, "")
  if name == "Follow harmony" or name == "Chord wheel" then
    reaper.TrackFX_SetParam(track, fx, i, 1)
    log(name .. " is on")
  end
end
reaper.TrackFX_Show(track, fx, 3)

local last
local function watch()
  if reaper.file_exists(folder .. "/play") then
    os.remove(folder .. "/play")
    reaper.GetSet_LoopTimeRange(true, true, 0, 16, false)
    reaper.GetSetRepeat(1)
    reaper.OnPlayButton()
  end
  if reaper.file_exists(folder .. "/reopen") then
    os.remove(folder .. "/reopen")
    reaper.TrackFX_Show(track, fx, 2)
    reaper.TrackFX_Show(track, fx, 3)
    log("window reopened")
  end
  local state = reaper.GetPlayState() .. ", " .. reaper.CountMediaItems(0) .. " items, " .. ({ reaper.CountProjectMarkers(0) })[1] .. " markers, " .. reaper.CountTracks(0) .. " tracks"
  if state ~= last then
    log("play state " .. state)
    last = state
  end
  reaper.defer(watch)
end
watch()
