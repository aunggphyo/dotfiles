-- Native Lua harness. Run from the repo: lua tests/mpv/osc.lua
local root='.config/mpv/'
local file=assert(io.open(root..'script-opts/arch-theme.json')); local json=file:read('*a'); file:close()
local theme={}
for k,v in json:gmatch('"([%w_]+)"%s*:%s*"([^"\n]*)"') do theme[k]=v end
for k,v in json:gmatch('"([%w_]+)"%s*:%s*([%d%.]+)') do theme[k]=tonumber(v) end
local now,w,h,mx,my=0,1920,1080,0,0
local props={pause=true,volume=100,mute=false,duration=120,['time-pos']=0,seekable=true,
    ['display-hidpi-scale']=1,['loop-file']='no',['video-aspect-override']=-1,
    ['track-list']={{type='sub',id=1,lang='en',selected=true},{type='sub',id=2,lang='fr'},
        {type='audio',id=1,selected=true},{type='audio',id=2}},playlist={}}
local bindings,areas,enabled,observers,events,messages,clock={},{},{},{},{},{},{}
local updates,viewport_reads=0,0
local overlay={update=function() updates=updates+1 end,remove=function(self) self.data='' end}
local feedback={update=function(self) self.visible=true end,remove=function(self) self.visible=false end}
local created=0
local commands={}
local enabled_flags={}
local function advance(dt)
    local finish=now+dt
    for _=1,10000 do
        local next_timer
        for _,t in ipairs(clock) do if not t.dead and t.at<=finish and (not next_timer or t.at<next_timer.at) then next_timer=t end end
        if not next_timer then now=finish; return end
        now=next_timer.at; next_timer.dead=true; next_timer.fn()
    end
    error('Timer loop')
end
local function update(k,v)
    props[k]=v
    for _,fn in ipairs(observers[k] or {}) do fn(k,v) end
end
local mp={msg={error=error},get_property_native=function(k,d) local v=props[k]; if v==nil then return d else return v end end,
    get_osd_size=function() viewport_reads=viewport_reads+1; return w,h end,get_mouse_pos=function() return mx,my end,get_time=function() return now end,
    create_osd_overlay=function() created=created+1; return created==1 and overlay or feedback end,find_config_file=function(p) return root..p end,
    add_timeout=function(dt,fn)
        local t={at=now+dt,fn=fn,kill=function(self) self.dead=true end,
            resume=function(self) self.dead=false; self.at=now+dt end}
        clock[#clock+1]=t; return t
    end,
    set_key_bindings=function(list,name,flags) assert(flags=='force'); bindings[name]=list end,
    enable_key_bindings=function(name,flags) assert(flags~='force'); enabled[name]=true; enabled_flags[name]=flags end,
    disable_key_bindings=function(name) enabled[name]=false end,
    set_mouse_area=function(x,y,x2,y2,name) areas[name]={x=x,y=y,x2=x2,y2=y2} end,
    observe_property=function(k,_,fn) observers[k]=observers[k] or {}; table.insert(observers[k],fn) end,
    register_event=function(k,fn) events[k]=fn end,register_script_message=function(k,fn) messages[k]=fn end,
    set_property_native=update,set_property=update}
mp.commandv=function(cmd,key,value,extra)
    if cmd=='no-osd' then cmd,key,value=key,value,extra end
    commands[#commands+1]={cmd,key,value}
    if cmd=='cycle' then update(key,not props[key]) elseif cmd=='seek' then update('time-pos',value and value:find('absolute',1,true) and key or props['time-pos']+key) end
    return true
end
package.preload.mp=function() return mp end
package.preload['mp.options']=function() return {read_options=function() end} end
package.preload['mp.utils']=function() return {parse_json=function() return theme end} end
assert(loadfile(root..'scripts/arch-osc.lua'))(); advance(0.1)
local function key(group,name,event)
    for _,b in ipairs(assert(bindings[group])) do if b[1]==name then
        local fn=b[event=='down' and 3 or event=='up' and 4 or 2]; if fn then fn() end; return
    end end
    error('Missing binding '..name)
end
local function move(x,y)
    mx,my=x,y; key('arch-motion','mouse_move'); advance(0.04)
end
local function click(x,y)
    move(x,y); key('arch-input','MBTN_LEFT','down'); key('arch-input','MBTN_LEFT','up'); advance(0.04)
end
local function panel() return assert(areas['arch-input']) end
assert(enabled_flags['arch-motion']=='allow-vo-dragging','Paused cursor must stay visible')
local p=panel()
assert(p.x==700 and p.x2==1220,'520px centered reference panel')
assert(p.y2-p.y==70 and h-p.y2==16,'Compact height and bottom offset')
-- Independent center stays fixed for volume changes and longer timestamp formats.
for _,v in ipairs({0,99,100}) do
    update('volume',v); advance(.04)
    click(960, p.y+23); assert(props.pause==false); click(960,p.y+23); assert(props.pause==true)
    assert(panel().x==700 and panel().x2==1220)
end
-- Check compact play bounds, the gaps beside it, and both seek buttons.
click(974.9,p.y+23); assert(not props.pause)
click(974.9,p.y+23); assert(props.pause)
click(975.1,p.y+23); assert(props.pause,'The 8px gap must not activate play')
update('time-pos',60); click(995,p.y+23); assert(props['time-pos']==70)
click(925,p.y+23); assert(props['time-pos']==60)
click(p.x2-23,p.y+23); assert(props.fullscreen)
click(p.x2-23,p.y+23); assert(not props.fullscreen)
move(p.x+26,p.y+23); key('arch-volume','WHEEL_UP'); assert(props.volume==105)
update('volume',5); key('arch-volume','WHEEL_DOWN'); assert(props.volume==0)
key('arch-volume','WHEEL_DOWN'); assert(props.volume==0)
update('volume',65); click(p.x+26,p.y+23); assert(props.mute and props.volume==65)
click(p.x+26,p.y+23); assert(not props.mute and props.volume==65)
-- Icon tooltip delay, immediate cancellation, and per-target reset.
move(960,p.y+23); advance(.70); assert(not overlay.data:find('}Play\n',1,true))
advance(.12); assert(overlay.data:find('}Play\n',1,true))
move(995,p.y+23); advance(.70); assert(not overlay.data:find('}Forward 10s\n',1,true))
advance(.12); assert(overlay.data:find('}Forward 10s\n',1,true))
-- Continuous seek, including segment gaps and dragging beyond the panel.
local left=p.x+12+57.6+8; local right=p.x2-12-57.6-8
move(left+(right-left)*.371,p.y+53)
key('arch-input','MBTN_LEFT','down'); advance(.04)
assert(overlay.data:find(string.format(',%.3f)',p.y-16),1,true),'Timeline tooltip stays above the compact panel')
assert(math.abs(props['time-pos']-44.52)<.001,'Seek must not snap to a segment')
move(1910,100); key('arch-input','MBTN_LEFT','up'); advance(.04)
assert(props['time-pos']==120 and panel().x==700)
update('time-pos',0); advance(.04)
local function fills() local _,n=overlay.data:gsub('\\clip%(',''); return n end
assert(fills()==0)
update('time-pos',1); advance(.04); assert(fills()==1)
update('time-pos',120); advance(.04); assert(fills()==40)
local sw=((right-left)-39*2)/40
update('time-pos',120*(sw+1)/(right-left)); advance(.04)
assert(fills()==1,'Progress in the first gap cannot fill the next segment')
local clip_end=assert(overlay.data:match('\\clip%(7,m %d+ %d+ l (%d+)'))
assert(tonumber(clip_end)==math.floor((left+sw)*64),'Filled segment ends at the actual gap')
update('time-pos',120); advance(.04)
update('seekable',false); click(left,p.y+53); assert(props['time-pos']==120)
update('seekable',true)
-- Subtitle selection, only one popup, outside click, and Escape scoping.
click(p.x2-89,p.y+23); assert(enabled['arch-menu-keys'])
local menu=areas['arch-scroll']; assert(menu.x>=0 and menu.y>=0 and menu.x2<=w and menu.y2<=h)
click(menu.x+30,menu.y+36+2*28+13); assert(props.sid==2 and props['sub-visibility'])
assert(not enabled['arch-menu-keys'])
click(p.x2-89,p.y+23); menu=areas['arch-scroll']; click(menu.x+30,menu.y+49); assert(props.sid=='no')
click(p.x2-89,p.y+23); click(p.x2-45,p.y+23)
assert(overlay.data:find('}Settings\n',1,true),'Switch popups with one click')
assert(enabled['arch-menu-keys']); key('arch-menu-keys','ESC'); advance(.04)
assert(not enabled['arch-menu-keys'])
-- Settings write the existing speed, loop-file, and aspect properties.
local function setting_row(index)
    click(p.x2-45,p.y+23)
    local r=areas['arch-scroll']; click(r.x+30,r.y+49+(index-1)*28)
end
setting_row(1); menu=areas['arch-scroll']; click(menu.x+30,menu.y+49+5*28); assert(props.speed==1.5)
setting_row(4); assert(props['loop-file']=='inf'); setting_row(4); assert(props['loop-file']=='no')
setting_row(5); menu=areas['arch-scroll']; click(menu.x+30,menu.y+49+28); assert(props['video-aspect-override']==16/9)
-- Long playlists can scroll to an item beyond the first page.
for i=1,80 do props.playlist[i]={filename='item-'..i,current=i==1} end
click(p.x2-67,p.y+23); for _=1,35 do key('arch-scroll','WHEEL_DOWN') end; advance(.04)
menu=areas['arch-scroll']; click(menu.x+30,menu.y+49); assert(props['playlist-pos']==35)
-- Auto-hide only during playback away from controls; no permanent animation timer.
update('pause',false); move(0,0); advance(2.3); assert(not enabled['arch-input'])
assert(enabled_flags['arch-motion']:find('allow%-hide%-cursor'),'Playing cursor may auto-hide')
local hidden=overlay.data; update('time-pos',40); advance(.2); assert(overlay.data==hidden)
move(10,10); advance(.2); assert(enabled['arch-input'])
move(p.x+8,p.y+8); advance(3); assert(enabled['arch-input'])
update('pause',true); move(0,0); advance(3); assert(enabled['arch-input'])
local settled=updates; advance(60); assert(updates==settled,'Paused UI must not redraw continuously')
for _=1,1000 do update('volume',props.volume) end
advance(.1); assert(updates==settled,'Unchanged state must not update the overlay')
update('duration',7201); advance(.04); assert(overlay.data:find('2:00:01',1,true)); assert(panel().x==700)
for _,scale in ipairs({1,1.25,1.5,2}) do
    update('display-hidpi-scale',scale)
    for _,size in ipairs({{100,60},{320,200},{480,270},{1280,720},{1920,1080},{2560,1440},{3840,2160},{3440,1440},{800,1600}}) do
        w,h=size[1],size[2]; update('osd-dimensions',{}); advance(.04)
        p=panel(); assert(math.abs((p.x+p.x2)/2-w/2)<.001)
        local vol=areas['arch-volume']; local actual_scale=(vol.x2-vol.x)/65
        local fluid=math.max(.85,math.min(1.6,math.min(w/(1920*scale),h/(1080*scale))^.75))
        local expected=math.min(scale*fluid,w/272,h/240)
        assert(math.abs(actual_scale-expected)<.001,'One shared viewport/DPI scale')
        assert(w-p.x2>=8*actual_scale and h-p.y2>=15.999*actual_scale,'Viewport margins')
        assert(math.abs((p.y2-p.y)/actual_scale-70)<.001,'Height keeps its proportions')
        for _,v in ipairs({0,99,100}) do
            update('volume',v); advance(.04)
            click(w/2,p.y+23*actual_scale); assert(not props.pause)
            click(w/2,p.y+23*actual_scale); assert(props.pause)
        end
        assert(vol.x2<=(p.x+p.x2)/2-47*actual_scale,'Volume must never overlap rewind')
        assert(p.x>=0 and p.x2<=w and p.y>=0 and p.y2<=h)
    end
end
-- Media/display resolution and time progress do not change viewport geometry.
w,h=1920,1080; update('display-hidpi-scale',1); update('osd-dimensions',{}); advance(.04)
local before=panel().x
local reads=viewport_reads
for _,position in ipairs({0,3599,3600,7200}) do
    update('time-pos',position); advance(.04); assert(panel().x==before)
end
assert(viewport_reads==reads,'Playback updates must reuse cached layout')
update('video-params',{w=7680,h=4320}); update('display-width',7680); advance(.04)
assert(panel().x==before)
-- The OSD properties, rather than the video or fallback size, own geometry.
update('osd-width',1280); update('osd-height',720); advance(.04)
assert(math.abs((panel().x+panel().x2)/2-640)<.001)
assert(math.abs(panel().x2-panel().x-442)<.001,'720p uses the lower fluid bound')
update('osd-width',nil); update('osd-height',nil)
update('osd-dimensions',{w=2560,h=1440,ml=200,mr=200}); advance(.04)
assert(math.abs((panel().x+panel().x2)/2-1280)<.001,'Use viewport including letterboxing')
update('osd-dimensions',{}); advance(.04)
-- A stationary pointer is remapped when DPI/viewport geometry changes.
move(w/2,panel().y+23); update('display-hidpi-scale',1.25); advance(.04)
local sc=(areas['arch-volume'].x2-areas['arch-volume'].x)/65
click(w/2,panel().y+23*sc); assert(not props.pause)
click(w/2,panel().y+23*sc); assert(props.pause)
-- A separate overlay, one idle timeout, and native observations after startup.
assert(created==2 and not feedback.visible)
update('volume',85); advance(.1); assert(not feedback.visible,'Startup is silent')
events['playback-restart']()
update('volume',105); advance(.04)
assert(feedback.visible and feedback.data:find('}105%\n',1,true))
local amplified=feedback.data
update('volume-max',150); advance(.04); assert(feedback.data~=amplified,'Configured volume maximum scales the gauge')
local unchanged=feedback.data
advance(1.2); update('volume',109); advance(.35)
assert(feedback.visible and feedback.data~=unchanged,'New volume restarts the timeout')
advance(1.16); assert(not feedback.visible,'Hide after 1500 ms of inactivity')
update('mute',true); advance(.04); assert(feedback.visible and feedback.data:find('}109%\n',1,true))
p=panel()
move(p.x+26*sc,p.y+23*sc); key('arch-volume','WHEEL_UP'); advance(.04)
assert(props.volume==114 and not feedback.visible,'Controller wheel stays quiet and supports amplification')
update('time-pos',20); advance(.2); assert(not feedback.visible,'Normal playback is silent')
messages.feedback('seek','5'); advance(.04)
assert(feedback.visible and feedback.data:find('+5s',1,true))
assert(props['time-pos']==25)
events['playback-restart'](); advance(.04)
assert(feedback.data:find('00:25',1,true))
update('audio-delay',-.125); advance(.04); assert(feedback.data:find('-125 ms',1,true))
events['start-file'](); update('volume',90); advance(.2); assert(not feedback.visible)
events.shutdown(); for _,v in pairs(enabled) do assert(not v) end
print('PASS: alignment, volume, mute, tooltips, continuous seeking, segments, menus, playlist scrolling, auto-hide, long timestamps, scaling, cleanup')
