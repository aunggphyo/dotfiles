-- Arch OSC: native mpv properties, ASS vectors, and bounded mouse input sections.
local mp = require 'mp'
local utils = require 'mp.utils'
local options = require 'mp.options'
local icons = dofile(assert(mp.find_config_file('arch-icons.lua'), 'Missing Arch Lucide icon registry'))
local o = {scale=1, panel_width=78, max_panel_width=520, panel_opacity=0.92,
    panel_radius=12, bottom_offset=16, auto_hide_delay=2, tooltip_delay=0.8,
    timeline_segments=40, timeline_height=6, timeline_gap=2, volume_step=5,
    seek_step=10, fade_duration=0.15}
options.read_options(o, 'arch-osc')
-- Reference dimensions shared by ASS geometry and mouse targets.
local ui={padding_x=12, padding_y=8, row_height=30, row_gap=6, time_height=18,
    time_gap=8, timeline_hit=22, volume_hit=24, volume_gap=5, percentage_width=36, secondary_icon=16,
    secondary_gap=6, primary_hit=24, play_hit=30, primary_gap=8}
ui.volume_width=ui.volume_hit+ui.volume_gap+ui.percentage_width
ui.secondary_pitch=ui.secondary_icon+ui.secondary_gap
ui.primary_offset=(ui.play_hit+ui.primary_hit)/2+ui.primary_gap
ui.panel_height=2*ui.padding_y+ui.row_height+ui.row_gap+ui.time_height
ui.right_inset=ui.padding_x+ui.secondary_pitch/2
local function clamp(v, a, b) return math.max(a, math.min(b, v)) end
for key, limits in pairs({scale={0.25,4}, panel_width={20,100}, max_panel_width={240,2000},
    panel_opacity={0,1}, panel_radius={0,80}, bottom_offset={0,200}, auto_hide_delay={0.1,60},
    tooltip_delay={0,10}, timeline_segments={1,200}, timeline_height={1,20},
    timeline_gap={0,10}, volume_step={1,100}, seek_step={0.1,600}, fade_duration={0,1}}) do
    o[key] = clamp(o[key], limits[1], limits[2])
end
o.timeline_segments = math.floor(o.timeline_segments)
local theme, layout, targets = {}, nil, {}
local overlay = mp.create_osd_overlay('ass-events')
-- Script overlays leave mpv's subtitle placement and video margins untouched.
overlay.z = 100
local state = {visible=true, alpha=1, x=-1, y=-1, hover=nil, tooltip=false,
    popup=nil, scroll=0, dragging=false, inside=false, dead=false}
local timers = {}
local render, request, motion, activity, close_menu
local function stop(name)
    if timers[name] then timers[name]:kill(); timers[name] = nil end
end
local function later(name, seconds, callback)
    stop(name)
    timers[name] = mp.add_timeout(seconds, function() timers[name]=nil; callback() end)
end
local function prop(name, default) return mp.get_property_native(name, default) end
local function load_theme()
    local path = mp.find_config_file('script-opts/arch-theme.json')
    local file = path and io.open(path, 'r')
    if not file then return false end
    local data = file:read('*a'); file:close()
    local t = utils.parse_json(data)
    if not t or not t.surface or not t.volume_green then return false end
    theme = t
    return true
end
if not load_theme() then
    mp.msg.error('Missing Arch theme: run arch desktop popup-theme --sync')
    return
end
-- #AARRGGBB -> ASS BGR plus inverse alpha; panel and fade multiply source alpha.
local function color(key, opacity)
    local c = theme[key] or theme.text
    local a,r,g,b = c:match('^#(%x%x)(%x%x)(%x%x)(%x%x)$')
    if not a then return '\\1c&HFFFFFF&' end
    local alpha = 255 - math.floor(tonumber(a,16) * (opacity or 1) * state.alpha + 0.5)
    return string.format('\\1c&H%s%s%s&\\1a&H%02X&', b,g,r,clamp(alpha,0,255))
end
local parts
local function emit(tags, text)
    parts[#parts+1] = '{\\r\\bord0\\shad0'..tags..'}'..text..'\n'
end
local function escape(s)
    return tostring(s):gsub('\\','\\e'):gsub('{','\\{'):gsub('}','\\}'):gsub('[\r\n]',' ')
end
local function text(x,y,label,size,key,align)
    emit(string.format('\\pos(%.3f,%.3f)\\an%d\\fn%s\\fs%.3f',x,y,align or 5,
        escape(theme.fontFamily),size)..color(key or 'text'),escape(label))
end
local function rect(x,y,w,h,r,key,opacity)
    if w<=0 or h<=0 then return end
    r=math.min(r,w/2,h/2)
    local k=r*0.55228475
    local path=string.format('m %f %f l %f %f b %f %f %f %f %f %f l %f %f b %f %f %f %f %f %f l %f %f b %f %f %f %f %f %f l %f %f b %f %f %f %f %f %f',
        x+r,y,x+w-r,y,x+w-r+k,y,x+w,y+r-k,x+w,y+r,
        x+w,y+h-r,x+w,y+h-r+k,x+w-r+k,y+h,x+w-r,y+h,
        x+r,y+h,x+r-k,y+h,x,y+h-r+k,x,y+h-r,
        x,y+r,x,y+r-k,x+r-k,y,x+r,y)
    emit('\\an7\\pos(0,0)\\p1'..color(key,opacity),path..' {\\p0}')
end
local icon_names={forward='fast-forward',subtitles='captions',playlist='list-video',
    fullscreen='maximize',restore='minimize',overflow='ellipsis',muted='volume-x',silent='volume'}
local function icon(name,x,y,size,key)
    if name=='volume' then
        name=prop('volume',0)>30 and 'volume-2' or 'volume-1'
    else name=icon_names[name] or name end
    emit('\\an7\\pos(0,0)\\p1'..color(key or 'text'),icons.path(name,x,y,size)..' {\\p0}')
end
local function timestamp(t, hours)
    if not t or t<0 or t==math.huge then return '--:--' end
    t=math.floor(t)
    if hours or t>=3600 then return string.format('%d:%02d:%02d',math.floor(t/3600),math.floor(t/60)%60,t%60) end
    return string.format('%02d:%02d',math.floor(t/60),t%60)
end
local function contains(r,x,y)
    return r and x>=r.x and x<=r.x+r.w and y>=r.y and y<=r.y+r.h
end
local function target(id,x,y,w,h,label,action)
    local r={id=id,x=x,y=y,w=w,h=h,label=label,action=action}
    targets[#targets+1]=r
    return r
end
local function can_seek() return prop('seekable',false) and (prop('duration',0) or 0)>0 end
local function seek_to(t)
    if can_seek() then mp.commandv('seek',clamp(t,0,prop('duration',0)),'absolute+exact') end
end
local function seek_pointer()
    if layout and layout.timeline then
        local r=layout.timeline
        seek_to(clamp((state.x-r.x)/r.w,0,1)*prop('duration',0))
    end
end
local function hovered()
    for i=#targets,1,-1 do if contains(targets[i],state.x,state.y) then return targets[i] end end
end
local function hover_reset()
    stop('tooltip'); state.tooltip=false; state.hover=nil
end
local function menu(kind, anchor)
    hover_reset()
    if state.popup==kind then close_menu(); return end
    local index=({subtitles=3,playlist=2,settings=1,overflow=0})[kind]
    state.anchor_offset=index and ui.right_inset+index*ui.secondary_pitch
        or state.anchor_offset or ui.right_inset
    state.popup=kind; state.anchor=anchor; state.scroll=0
    mp.enable_key_bindings('arch-menu-keys','')
    activity(); request()
end
close_menu=function()
    state.popup=nil; state.scroll=0; hover_reset()
    mp.disable_key_bindings('arch-menu-keys')
    activity(); request()
end
local function track_rows(kind)
    local rows={{label='Off',selected=prop(kind=='sub' and 'sid' or 'aid')=='no',
        action=function() mp.set_property(kind=='sub' and 'sid' or 'aid','no') end}}
    for _,t in ipairs(prop('track-list',{})) do if t.type==kind then
        local id=t.id
        local label=string.format('%d · %s',id,t.title or t.lang or t.codec or kind)
        if t.title and t.lang then label=label..' · '..t.lang end
        rows[#rows+1]={label=label,selected=t.selected,action=function()
            mp.set_property_native(kind=='sub' and 'sid' or 'aid',id)
            if kind=='sub' then mp.set_property_native('sub-visibility',true) end
        end}
    end end
    return rows
end
local function menu_rows()
    local kind=state.popup
    if kind=='subtitles' or kind=='subtitle tracks' then return 'Subtitles',track_rows('sub') end
    if kind=='audio tracks' then return 'Audio tracks',track_rows('audio') end
    if kind=='playlist' then
        local rows={}
        for i,item in ipairs(prop('playlist',{})) do
            local index=i-1
            rows[#rows+1]={label=item.title or item.filename:match('[^/]+$') or item.filename,
                selected=item.current,action=function() mp.set_property_native('playlist-pos',index) end}
        end
        if #rows==0 then rows={{label='Playlist is empty'}} end
        return 'Playlist',rows
    end
    if kind=='speed' then
        local rows={}
        for _,speed in ipairs({0.25,0.5,0.75,1,1.25,1.5,1.75,2,3}) do
            local v=speed
            rows[#rows+1]={label=string.format('%g×',v),selected=math.abs(prop('speed',1)-v)<0.001,
                action=function() mp.set_property_native('speed',v) end}
        end
        return 'Playback speed',rows
    end
    if kind=='aspect ratio' then
        local rows={}
        for _,entry in ipairs({{'Original',-1},{'16:9',16/9},{'4:3',4/3},{'21:9',21/9},{'Square',1}}) do
            local v=entry[2]
            rows[#rows+1]={label=entry[1],selected=math.abs(prop('video-aspect-override',-1)-v)<0.001,
                action=function() mp.set_property_native('video-aspect-override',v) end}
        end
        return 'Video aspect ratio',rows
    end
    local function submenu(name) return function() menu(name,state.anchor) end end
    if kind=='overflow' then return 'Controls',{
        {label='Subtitles',action=submenu('subtitles'),keep=true},
        {label='Playlist',action=submenu('playlist'),keep=true},
        {label='Settings',action=submenu('settings'),keep=true},
        {label=prop('fullscreen',false) and 'Exit fullscreen' or 'Fullscreen',action=function() mp.commandv('cycle','fullscreen') end}}
    end
    return 'Settings',{
        {label=string.format('Playback speed · %g×',prop('speed',1)),action=submenu('speed'),keep=true},
        {label='Audio tracks',action=submenu('audio tracks'),keep=true},
        {label='Subtitle tracks',action=submenu('subtitle tracks'),keep=true},
        {label='Loop playback',selected=prop('loop-file','no')~='no',action=function()
            mp.set_property('loop-file',prop('loop-file','no')=='no' and 'inf' or 'no') end},
        {label='Video aspect ratio',action=submenu('aspect ratio'),keep=true}}
end
local function area(name,r)
    if r then
        mp.set_mouse_area(r.x*layout.scale,r.y*layout.scale,(r.x+r.w)*layout.scale,(r.y+r.h)*layout.scale,name)
        mp.enable_key_bindings(name,'')
    else mp.disable_key_bindings(name) end
end
-- Geometry is invalidated by viewport/DPI changes, never by playback frames.
local layout_dirty=true
local function time_chars()
    -- Reserve HH:MM:SS even for short/unknown media; elapsed time cannot move it.
    return math.max(8,#timestamp(prop('duration',0)))
end
local function viewport()
    local dims=prop('osd-dimensions',{})
    local pw=prop('osd-width',dims.w or 0)
    local ph=prop('osd-height',dims.h or 0)
    if pw<=0 or ph<=0 then pw,ph=mp.get_osd_size() end
    local dpi=prop('display-hidpi-scale',1)
    if type(dpi)~='number' or dpi<=0 or dpi~=dpi or dpi==math.huge then dpi=1 end
    return pw,ph,dpi
end
local function make_layout(pw,ph,dpi,chars)
    -- Normalize the viewport by DPI before fluid scaling; apply DPI exactly once.
    -- The shorter relative axis limits ultrawide and tall/narrow windows alike.
    local fluid=clamp(math.min(pw/(1920*dpi),ph/(1080*dpi))^0.75,0.85,1.6)
    local scale=o.scale*dpi*fluid
    local tw=chars*7.2
    local minimum=math.max(256,2*(ui.padding_x+tw+ui.time_gap)+40)
    -- Fit overrides the usual lower bound only when the viewport is too small.
    scale=math.min(scale,pw/(minimum+16),ph/(2*(o.bottom_offset+ui.panel_height+34)))
    local w,h=pw/scale,ph/scale
    local width=clamp(math.min(o.max_panel_width,w*o.panel_width/100),minimum,w-16)
    local l={scale=scale,w=w,h=h,time_chars=chars,pw=pw,ph=ph,dpi=dpi,
        panel={x=(w-width)/2,y=h-o.bottom_offset-ui.panel_height,w=width,h=ui.panel_height}}
    local p=l.panel
    l.cx=w/2; l.cy=p.y+ui.padding_y+ui.row_height/2
    l.time_y=p.y+ui.padding_y+ui.row_height+ui.row_gap+ui.time_height/2
    l.secondary_right=p.x+p.w-ui.right_inset
    l.compact=width<320
    l.volume={x=p.x+ui.padding_x,y=p.y+ui.padding_y,w=ui.volume_width,h=ui.row_height}
    l.time_left=p.x+ui.padding_x+tw/2; l.time_right=p.x+p.w-ui.padding_x-tw/2
    l.timeline={x=p.x+ui.padding_x+tw+ui.time_gap,y=l.time_y-ui.timeline_hit/2,
        w=p.w-2*(ui.padding_x+tw+ui.time_gap),h=ui.timeline_hit}
    local t=l.timeline
    l.segment_gap=math.min(o.timeline_gap,t.w/(o.timeline_segments*2))
    l.segment_width=(t.w-(o.timeline_segments-1)*l.segment_gap)/o.timeline_segments
    return l
end
local function button(id,x,size,name,label,action)
    local y=layout.cy
    local hit=(id=='rewind' or id=='forward') and ui.primary_hit or ui.secondary_pitch
    target(id,x-hit/2,y-ui.row_height/2,hit,ui.row_height,label,action)
    if state.hover==id then rect(x-hit/2,y-ui.row_height/2,hit,ui.row_height,theme.controlRadius,'hover') end
    icon(name,x,y,size,state.hover==id and 'text' or 'muted')
end
local function popup()
    local title,rows=menu_rows()
    local p=layout.panel
    local width=math.min(320,layout.w-16)
    local count=math.max(1,math.min(#rows,math.floor((p.y-20-44)/28)))
    local height=44+count*28
    local anchor=layout.compact and layout.secondary_right
        or p.x+p.w-(state.anchor_offset or ui.right_inset)
    local x=clamp(anchor-width+22,8,layout.w-width-8)
    local y=clamp(p.y-height-10,8,layout.h-height-8)
    local r={x=x,y=y,w=width,h=height}
    layout.menu=r; layout.menu_count=count; layout.menu_total=#rows
    state.scroll=clamp(state.scroll,0,math.max(0,#rows-count))
    rect(x,y,width,height,theme.panelRadius,'border')
    rect(x+1,y+1,width-2,height-2,theme.panelRadius-1,'surface',o.panel_opacity)
    text(x+14,y+21,title,12,'text',4)
    for n=1,count do
        local index=n+state.scroll
        local row=rows[index]
        if row then
            local ry=y+36+(n-1)*28
            local id='row-'..index
            if row.selected or state.hover==id then rect(x+6,ry,width-12,26,theme.rowRadius,'hover') end
            -- Truncate by Unicode codepoint; ASS clip is a final bound for wide glyphs.
            local max=math.floor((width-54)/7.2)
            local label=row.label
            local chars={}; for c in label:gmatch('[%z\1-\127\194-\244][\128-\191]*') do chars[#chars+1]=c end
            if #chars>max then label=table.concat(chars,'',1,max-1)..'…' end
            text(x+14,ry+13,label,12,row.selected and 'text' or 'muted',4)
            if row.selected then icon('check',x+width-19,ry+13,12,'volume_green') end
            target(id,x+6,ry,width-12,28,nil,function()
                if row.action then row.action() end
                if not row.keep then close_menu() end
            end)
        end
    end
    if #rows>count then
        local rail=height-44
        rect(x+width-4,y+36+rail*state.scroll/#rows,2,rail*count/#rows,1,'muted',0.6)
    end
end
render=function()
    if state.dead then return end
    if layout_dirty then
        local pw,ph,dpi=viewport()
        local chars=time_chars()
        if pw<=0 or ph<=0 then
            layout=nil
        elseif not layout or layout.pw~=pw or layout.ph~=ph or layout.dpi~=dpi or layout.time_chars~=chars then
            layout=make_layout(pw,ph,dpi,chars)
        end
        layout_dirty=layout==nil
    end
    targets={}
    if not layout then overlay:remove(); return end
    layout.center=nil; layout.menu=nil
    local p=layout.panel
    -- Mouse coordinates come from the VO in pixels, ASS uses logical pixels.
    if state.inside then
        local mx,my=mp.get_mouse_pos(); state.x=mx/layout.scale; state.y=my/layout.scale
    else state.x=-1; state.y=-1 end
    parts={}
    if state.alpha>0 then
        local radius=o.panel_radius==12 and theme.radiusLg or o.panel_radius
        rect(p.x,p.y,p.w,p.h,radius,'border',o.panel_opacity)
        rect(p.x+1,p.y+1,p.w-2,p.h-2,math.max(0,radius-1),'surface',o.panel_opacity)
        local vol=clamp(prop('volume',0),0,100)
        local muted=prop('mute',false)
        local semantic=(muted or vol==0) and 'neutral' or vol<=30 and 'blue' or vol<=70 and 'green' or vol<=85 and 'amber' or 'red'
        local vr=layout.volume
        target('volume',vr.x,vr.y,vr.w,vr.h,muted and 'Unmute' or 'Mute',function() mp.commandv('cycle','mute') end)
        if state.hover=='volume' then rect(vr.x,vr.y,vr.w,vr.h,theme.controlRadius,'hover') end
        icon(muted and 'muted' or vol==0 and 'silent' or 'volume',vr.x+ui.volume_hit/2,layout.cy,20,'volume_'..semantic)
        text(vr.x+ui.volume_hit+ui.volume_gap+ui.percentage_width/2,layout.cy,string.format('%d%%',math.floor(vol+0.5)),12,'volume_'..semantic)
        local cx,cy=layout.cx,layout.cy
        button('rewind',cx-ui.primary_offset,18,'rewind',string.format('Rewind %gs',o.seek_step),function() seek_to(prop('time-pos',0)-o.seek_step) end)
        target('play',cx-ui.play_hit/2,cy-ui.play_hit/2,ui.play_hit,ui.play_hit,prop('pause',false) and 'Play' or 'Pause',function() mp.commandv('cycle','pause') end)
        if state.hover=='play' then rect(cx-ui.play_hit/2,cy-ui.play_hit/2,ui.play_hit,ui.play_hit,theme.controlRadius,'hover') end
        icon(prop('pause',false) and 'play' or 'pause',cx,cy,24)
        button('forward',cx+ui.primary_offset,18,'forward',string.format('Forward %gs',o.seek_step),function() seek_to(prop('time-pos',0)+o.seek_step) end)
        local right=layout.secondary_right
        if layout.compact then
            button('overflow',right,ui.secondary_icon,'overflow','Settings',function() menu('overflow',right) end)
        else
            for i,entry in ipairs({{'subtitles','Subtitles'},{'playlist','Playlist'},{'settings','Settings'},{'fullscreen',prop('fullscreen',false) and 'Exit fullscreen' or 'Fullscreen'}}) do
                local name,label=entry[1],entry[2]
                local x=right-(4-i)*ui.secondary_pitch
                button(name,x,ui.secondary_icon,name=='fullscreen' and prop('fullscreen',false) and 'restore' or name,label,function()
                    if name=='fullscreen' then mp.commandv('cycle','fullscreen') else menu(name,x) end
                end)
            end
        end
        local duration=prop('duration',0) or 0
        local position=prop('time-pos',0) or 0
        local hours=duration>=3600
        text(layout.time_left,layout.time_y,timestamp(position,hours),11.5,'text')
        text(layout.time_right,layout.time_y,timestamp(duration>0 and duration or nil,hours),11.5,'muted')
        local t=layout.timeline
        local gap,sw=layout.segment_gap,layout.segment_width
        local progress=duration>0 and clamp(position/duration,0,1) or 0
        for i=0,o.timeline_segments-1 do
            local x=t.x+i*(sw+gap)
            local y=t.y+(t.h-o.timeline_height)/2
            rect(x,y,sw,o.timeline_height,1.5,'muted',0.28)
            -- Clip a complete rounded segment for an accurate partial fill.
            local fill=clamp((t.x+progress*t.w-x)/sw,0,1)
            if fill>0 then
                rect(x,y,sw,o.timeline_height,1.5,'volume_green')
                parts[#parts]=parts[#parts]:gsub('\\r','\\r'..string.format(
                    '\\clip(7,m %d %d l %d %d %d %d %d %d)',
                    math.floor(x*64),math.floor(y*64),math.floor((x+sw*fill)*64),math.floor(y*64),
                    math.floor((x+sw*fill)*64),math.ceil((y+o.timeline_height)*64),
                    math.floor(x*64),math.ceil((y+o.timeline_height)*64)),1)
            end
        end
        target('timeline',t.x,t.y,t.w,t.h,nil,function() end)
        if prop('pause',false) then
            local x,y=layout.w/2,layout.h/2
            if y+26<=p.y then
                rect(x-26,y-26,52,52,26,'surface',0.65)
                icon('play',x,y,24)
                target('center-play',x-26,y-26,52,52,'Play',function() mp.set_property_native('pause',false) end)
                layout.center={x=x-26,y=y-26,w=52,h=52}
            end
        end
        if state.popup then popup() end
        local hit=hovered()
        if hit and hit.id=='timeline' and can_seek() and not state.popup then
            local label=timestamp(clamp((state.x-t.x)/t.w,0,1)*duration,hours)
            local width=#label*7.5+16
            local x=clamp(state.x-width/2,8,layout.w-width-8)
            rect(x,p.y-28,width,24,theme.controlRadius,'surface',0.96)
            text(x+width/2,p.y-16,label,11.5)
        elseif state.tooltip and hit and hit.label and not state.popup then
            local width=#hit.label*7.2+16
            local x=clamp(hit.x+hit.w/2-width/2,8,layout.w-width-8)
            rect(x,hit.y-32,width,24,theme.controlRadius,'surface',0.96)
            text(x+width/2,hit.y-20,hit.label,11.5)
        end
    end
    local resized=overlay.res_x~=layout.w or overlay.res_y~=layout.h
    overlay.res_x=layout.w; overlay.res_y=layout.h
    local data=table.concat(parts)
    if resized or data~=overlay.data then overlay.data=data; overlay:update() end
    local keep_cursor=prop('pause',false) or state.popup~=nil or state.dragging
    if keep_cursor~=state.keep_cursor then
        mp.enable_key_bindings('arch-motion',keep_cursor and 'allow-vo-dragging'
            or 'allow-vo-dragging+allow-hide-cursor')
        state.keep_cursor=keep_cursor
    end
    local active=state.visible
    area('arch-input',active and (state.popup and {x=0,y=0,w=layout.w,h=layout.h} or p) or nil)
    area('arch-center',active and not state.popup and layout.center or nil)
    area('arch-volume',active and layout.volume or nil)
    area('arch-scroll',state.popup and layout.menu or nil)
    mp.set_mouse_area(0,0,layout.w*layout.scale,layout.h*layout.scale,'arch-motion')
    if state.dragging then area('arch-input',{x=0,y=0,w=layout.w,h=layout.h}) end
end
request=function()
    if not timers.render and not state.dead then later('render',0.016,render) end
end
local function fade(show)
    stop('fade')
    state.visible=show
    local from=state.alpha
    local start=mp.get_time()
    local function step()
        local t=o.fade_duration==0 and 1 or clamp((mp.get_time()-start)/o.fade_duration,0,1)
        state.alpha=from+((show and 1 or 0)-from)*t
        request()
        if t<1 then later('fade',1/30,step) end
    end
    step()
end
activity=function()
    stop('hide')
    if not state.visible then load_theme(); fade(true) end
    if prop('pause',false) or state.dragging or state.popup or (layout and contains(layout.panel,state.x,state.y)) then return end
    later('hide',o.auto_hide_delay,function()
        hover_reset(); fade(false)
    end)
end
motion=function()
    if not layout then request(); return end
    local x,y=mp.get_mouse_pos()
    local was_over=contains(layout.panel,state.x,state.y)
    state.x=x/layout.scale; state.y=y/layout.scale; state.inside=true
    if not was_over and contains(layout.panel,state.x,state.y) then load_theme() end
    if state.dragging then seek_pointer() end
    activity()
    local hit=hovered()
    local id=hit and hit.id or nil
    if id~=state.hover then
        hover_reset(); state.hover=id
        if hit and hit.label and not state.popup then
            later('tooltip',o.tooltip_delay,function() state.tooltip=true; request() end)
        end
    end
    request()
end
local function click(event)
    if event.event=='down' or event.event=='press' then
        hover_reset(); activity()
        local hit=hovered()
        if state.popup and (not layout.menu or not contains(layout.menu,state.x,state.y)) then
            if hit and ({subtitles=true,playlist=true,settings=true,overflow=true})[hit.id] then
                hit.action()
            else close_menu() end
            request(); return
        end
        if hit then
            if hit.id=='timeline' and can_seek() then state.dragging=event.event=='down'; seek_pointer(); request()
            elseif hit.action then hit.action(); request() end
        end
    elseif event.event=='up' and state.dragging then
        seek_pointer(); state.dragging=false; activity(); request()
    end
end
local function volume(delta)
    mp.set_property_native('volume',clamp(prop('volume',0)+delta*o.volume_step,0,100))
    hover_reset(); activity(); request()
end
local left={'MBTN_LEFT',function() click({event='press'}) end,
    function() click({event='down'}) end,function() click({event='up'}) end}
mp.set_key_bindings({left, {'MBTN_LEFT_DBL',function() end}},'arch-input','force')
mp.set_key_bindings({left},'arch-center','force')
mp.set_key_bindings({{'WHEEL_UP',function() volume(1) end},{'WHEEL_DOWN',function() volume(-1) end}},'arch-volume','force')
mp.set_key_bindings({{'WHEEL_UP',function() state.scroll=math.max(0,state.scroll-1); request() end},
    {'WHEEL_DOWN',function() state.scroll=state.scroll+1; request() end}},'arch-scroll','force')
mp.set_key_bindings({{'ESC',close_menu}},'arch-menu-keys','force')
mp.set_key_bindings({{'mouse_move',motion},{'mouse_leave',function()
    state.inside=false; state.x=-1; state.y=-1; hover_reset()
    if state.dragging then state.dragging=false end
    activity(); request()
end}},'arch-motion','force')
mp.enable_key_bindings('arch-motion','allow-vo-dragging+allow-hide-cursor')
for _,name in ipairs({'time-pos','duration','pause','volume','mute','fullscreen','track-list',
    'playlist','speed','aid','sid','sub-visibility','loop-file','video-aspect-override','osd-dimensions','osd-width','osd-height','display-hidpi-scale'}) do
    mp.observe_property(name,'native',function()
        if name=='pause' then activity() end
        if name=='osd-dimensions' or name=='osd-width' or name=='osd-height' or name=='display-hidpi-scale' then
            layout_dirty=true; hover_reset()
        elseif name=='duration' and layout and layout.time_chars~=time_chars() then
            layout_dirty=true
        end
        if name~='time-pos' or state.visible or state.alpha>0 then request() end
    end)
end
mp.register_event('file-loaded',function() load_theme(); close_menu(); activity(); request() end)
mp.register_script_message('reload-theme',function() load_theme(); request() end)
mp.register_event('shutdown',function()
    state.dead=true
    for name in pairs(timers) do stop(name) end
    for _,name in ipairs({'arch-input','arch-center','arch-volume','arch-scroll','arch-motion','arch-menu-keys'}) do
        mp.disable_key_bindings(name)
    end
    overlay:remove()
end)
mp.set_property_native('osc',false)
activity(); request()
