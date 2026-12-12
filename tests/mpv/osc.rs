use super::*;
const LUA: &str = r###"local root='.config/mpv/'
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
-- Expose the fake mpv API to the Rust driver. Only the test sends commands.
local api={update=update, advance=advance, move=move, click=click, key=key,
    areas=areas, props=props, flags=enabled_flags, enabled=enabled, messages=messages,
    events=events, overlay=overlay, feedback=feedback, panel=panel,
    viewport=function(width,height) w,h=width,height; update('osd-dimensions',{}) end,
    reads=function() return viewport_reads end, updates=function() return updates end,
    created=function() return created end, pairs=pairs}
for line in io.lines() do
    local value=assert(load(line,'fixture','t',api))()
    local text=tostring(value)
    io.write(#text,'\n',text)
    io.flush()
end
"###;
struct Osc {
    process: Process,
    output: BufReader<std::process::ChildStdout>,
}
impl Osc {
    fn new() -> Self {
        let mut process = Process(
            Command::new("lua")
                .args(["-e", LUA])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let output = BufReader::new(process.0.stdout.take().unwrap());
        Self { process, output }
    }
    fn eval(&mut self, cmd: &str) -> String {
        writeln!(self.process.0.stdin.as_mut().unwrap(), "{cmd}").unwrap();
        let mut size = String::new();
        assert!(
            self.output.read_line(&mut size).unwrap() > 0,
            "Lua stopped during {cmd}"
        );
        let mut bytes = vec![0; size.trim().parse().unwrap()];
        self.output.read_exact(&mut bytes).unwrap();
        String::from_utf8(bytes).unwrap()
    }
    fn value(&mut self, expr: &str) -> String {
        self.eval(&format!("return {expr}"))
    }
    fn num(&mut self, expr: &str) -> f64 {
        self.value(expr).parse().unwrap()
    }
    fn tick(&mut self, action: &str) {
        self.eval(&format!("{action}; advance(.04)"));
    }
    fn expect(&mut self, expr: &str, expected: impl ToString) {
        assert_eq!(self.value(expr), expected.to_string(), "{expr}");
    }
    fn click(&mut self, x: f64, y: f64) {
        self.eval(&format!("click({x},{y})"));
    }
    fn menu(&mut self, index: u32) {
        self.eval(&format!(
            "local m=areas['arch-scroll']; click(m.x+30,m.y+49+{index}*28)"
        ));
    }
    fn fills(&mut self) -> usize {
        self.value("overlay.data").matches("\\clip(").count()
    }
    fn pause(&mut self, x: f64, y: f64) {
        for paused in [false, true] {
            self.click(x, y);
            self.expect("props.pause", paused);
        }
    }
    fn scale(&mut self) -> f64 {
        (self.num("areas['arch-volume'].x2") - self.num("areas['arch-volume'].x")) / 65.
    }
}
#[test]
#[ignore = "Lua"]
fn controls_and_seeking() {
    let mut osc = Osc::new();
    osc.expect("flags['arch-motion']", "allow-vo-dragging");
    assert_eq!(osc.num("panel().x"), 700.);
    assert_eq!(osc.num("panel().x2"), 1220.);
    let y = osc.num("panel().y");
    assert_eq!(y, 994.);
    assert_eq!(osc.num("panel().y2"), 1064.);
    for volume in [0, 99, 100] {
        osc.tick(&format!("update('volume',{volume})"));
        osc.pause(960., y + 23.);
        assert_eq!(osc.num("panel().x"), 700.);
        assert_eq!(osc.num("panel().x2"), 1220.);
    }
    osc.pause(974.9, y + 23.);
    osc.click(975.1, y + 23.);
    osc.expect("props.pause", true);
    osc.eval("update('time-pos',60)");
    for (x, pos) in [(995., 70), (925., 60)] {
        osc.click(x, y + 23.);
        osc.expect("props['time-pos']", pos);
    }
    for full in [true, false] {
        osc.click(1197., y + 23.);
        osc.expect("props.fullscreen", full);
    }
    osc.eval("move(726,1017); key('arch-volume','WHEEL_UP')");
    assert_eq!(osc.num("props.volume"), 105.);
    osc.eval("update('volume',5)");
    for _ in 0..2 {
        osc.eval("key('arch-volume','WHEEL_DOWN')");
        assert_eq!(osc.num("props.volume"), 0.);
    }
    osc.eval("update('volume',65)");
    for muted in [true, false] {
        osc.click(726., y + 23.);
        osc.expect("props.mute", muted);
        assert_eq!(osc.num("props.volume"), 65.);
    }
    for (x, label) in [(960, "Play"), (995, "Forward 10s")] {
        osc.eval(&format!("move({x},1017); advance(.70)"));
        let text = format!("}}{label}\n");
        assert!(!osc.value("overlay.data").contains(&text));
        osc.eval("advance(.12)");
        assert!(osc.value("overlay.data").contains(&text));
    }
    let left: f64 = 777.6;
    let width = 520. - 2. * 77.6;
    osc.tick(&format!(
        "move({},1047); key('arch-input','MBTN_LEFT','down')",
        left + width * 0.371
    ));
    assert!(osc.value("overlay.data").contains(",978.000)"));
    assert!((osc.num("props['time-pos']") - 44.52).abs() < 0.001);
    osc.tick("move(1910,100); key('arch-input','MBTN_LEFT','up')");
    assert_eq!(osc.num("props['time-pos']"), 120.);
    assert_eq!(osc.num("panel().x"), 700.);
    for (pos, count) in [(0, 0), (1, 1), (120, 40)] {
        osc.tick(&format!("update('time-pos',{pos})"));
        assert_eq!(osc.fills(), count);
    }
    let segment = (width - 39. * 2.) / 40.;
    osc.tick(&format!(
        "update('time-pos',{})",
        120. * (segment + 1.) / width
    ));
    assert_eq!(osc.fills(), 1);
    let data = osc.value("overlay.data");
    let clip = regex_lite::Regex::new(r"\\clip\(7,m \d+ \d+ l (\d+)").unwrap();
    assert_eq!(
        clip.captures(&data).unwrap()[1].parse::<f64>().unwrap(),
        ((left + segment) * 64.).floor()
    );
    osc.tick("update('time-pos',120)");
    osc.eval("update('seekable',false)");
    osc.click(left, y + 53.);
    assert_eq!(osc.num("props['time-pos']"), 120.);
}
#[test]
#[ignore = "Lua"]
fn menus_and_idle() {
    let mut osc = Osc::new();
    osc.click(1131., 1017.);
    osc.expect("enabled['arch-menu-keys']", true);
    for (key, max) in [("x", 1920.), ("y", 1080.), ("x2", 1920.), ("y2", 1080.)] {
        assert!((0.0..=max).contains(&osc.num(&format!("areas['arch-scroll'].{key}"))));
    }
    osc.menu(2);
    assert_eq!(osc.num("props.sid"), 2.);
    osc.expect("props['sub-visibility']", true);
    osc.expect("enabled['arch-menu-keys']", false);
    osc.click(1131., 1017.);
    osc.menu(0);
    osc.expect("props.sid", "no");
    osc.click(1131., 1017.);
    osc.click(1175., 1017.);
    assert!(osc.value("overlay.data").contains("}Settings\n"));
    osc.expect("enabled['arch-menu-keys']", true);
    osc.tick("key('arch-menu-keys','ESC')");
    osc.expect("enabled['arch-menu-keys']", false);
    osc.click(1175., 1017.);
    osc.menu(0);
    osc.menu(5);
    assert_eq!(osc.num("props.speed"), 1.5);
    for mode in ["inf", "no"] {
        osc.click(1175., 1017.);
        osc.menu(3);
        osc.expect("props['loop-file']", mode);
    }
    osc.click(1175., 1017.);
    osc.menu(4);
    osc.menu(1);
    assert!((osc.num("props['video-aspect-override']") - 16. / 9.).abs() < 1e-10);
    osc.eval("for i=1,80 do props.playlist[i]={filename='item-'..i,current=i==1} end");
    osc.click(1153., 1017.);
    osc.tick("for i=1,35 do key('arch-scroll','WHEEL_DOWN') end");
    osc.menu(0);
    assert_eq!(osc.num("props['playlist-pos']"), 35.);
    osc.eval("update('pause',false); move(0,0); advance(2.3)");
    osc.expect("enabled['arch-input']", false);
    assert!(
        osc.value("flags['arch-motion']")
            .contains("allow-hide-cursor")
    );
    let hidden = osc.value("overlay.data");
    osc.eval("update('time-pos',40); advance(.2)");
    osc.expect("overlay.data", hidden);
    for action in [
        "move(10,10); advance(.2)",
        "move(708,1002); advance(3)",
        "update('pause',true); move(0,0); advance(3)",
    ] {
        osc.eval(action);
        osc.expect("enabled['arch-input']", true);
    }
    let count = osc.value("updates()");
    osc.eval("advance(60)");
    osc.expect("updates()", &count);
    osc.eval("for i=1,1000 do update('volume',props.volume) end; advance(.1)");
    osc.expect("updates()", count);
}
#[test]
#[ignore = "Lua"]
fn viewport() {
    let mut osc = Osc::new();
    osc.tick("update('duration',7201)");
    assert!(osc.value("overlay.data").contains("2:00:01"));
    assert_eq!(osc.num("panel().x"), 700.);
    for scale in [1., 1.25, 1.5, 2.] {
        osc.eval(&format!("update('display-hidpi-scale',{scale})"));
        for (w, h) in [
            (100., 60.),
            (320., 200.),
            (480., 270.),
            (1280., 720.),
            (1920., 1080.),
            (2560., 1440.),
            (3840., 2160.),
            (3440., 1440.),
            (800., 1600.),
        ] {
            osc.tick(&format!("viewport({w},{h})"));
            let (x, y, r, b) = (
                osc.num("panel().x"),
                osc.num("panel().y"),
                osc.num("panel().x2"),
                osc.num("panel().y2"),
            );
            assert!((x + r - w).abs() < 0.001);
            let sc = osc.scale();
            let fluid = f64::min(w / (1920. * scale), h / (1080. * scale))
                .powf(0.75)
                .clamp(0.85, 1.6);
            assert!((sc - (scale * fluid).min(w / 272.).min(h / 240.)).abs() < 0.001);
            assert!(w - r >= 7.999 * sc && h - b >= 15.999 * sc && x >= 0. && y >= 0.);
            assert!(((b - y) / sc - 70.).abs() < 0.001);
            for v in [0, 99, 100] {
                osc.tick(&format!("update('volume',{v})"));
                osc.pause(w / 2., y + 23. * sc);
            }
            assert!(osc.num("areas['arch-volume'].x2") <= w / 2. - 47. * sc + 0.001);
        }
    }
    osc.tick("update('display-hidpi-scale',1); viewport(1920,1080)");
    let before = osc.num("panel().x");
    let reads = osc.value("reads()");
    for pos in [0, 3599, 3600, 7200] {
        osc.tick(&format!("update('time-pos',{pos})"));
        assert_eq!(osc.num("panel().x"), before);
    }
    osc.expect("reads()", reads);
    osc.tick("update('video-params',{w=7680,h=4320}); update('display-width',7680)");
    assert_eq!(osc.num("panel().x"), before);
    osc.tick("update('osd-width',1280); update('osd-height',720)");
    assert!((osc.num("panel().x") + osc.num("panel().x2") - 1280.).abs() < 0.001);
    assert!((osc.num("panel().x2") - osc.num("panel().x") - 442.).abs() < 0.001);
    osc.tick("update('osd-width',nil); update('osd-height',nil); update('osd-dimensions',{w=2560,h=1440,ml=200,mr=200})");
    assert!((osc.num("panel().x") + osc.num("panel().x2") - 2560.).abs() < 0.001);
    osc.tick("update('osd-dimensions',{})");
    osc.tick("move(960,panel().y+23); update('display-hidpi-scale',1.25)");
    let y = osc.num("panel().y") + 23. * osc.scale();
    osc.pause(960., y);
}
#[test]
#[ignore = "Lua"]
fn feedback() {
    let mut osc = Osc::new();
    osc.expect("created()", 2);
    osc.expect("not feedback.visible", true);
    osc.eval("update('volume',85); advance(.1)");
    osc.expect("not feedback.visible", true);
    osc.tick("events['playback-restart'](); update('volume',105)");
    osc.expect("feedback.visible", true);
    let amplified = osc.value("feedback.data");
    assert!(amplified.contains("}105%\n"));
    osc.tick("update('volume-max',150)");
    let previous = osc.value("feedback.data");
    assert_ne!(previous, amplified);
    osc.eval("advance(1.2); update('volume',109); advance(.35)");
    osc.expect("feedback.visible", true);
    assert_ne!(osc.value("feedback.data"), previous);
    osc.eval("advance(1.16)");
    osc.expect("feedback.visible", false);
    osc.tick("update('mute',true)");
    osc.expect("feedback.visible", true);
    assert!(osc.value("feedback.data").contains("}109%\n"));
    osc.tick("move(726,1017); key('arch-volume','WHEEL_UP')");
    assert_eq!(osc.num("props.volume"), 114.);
    osc.expect("feedback.visible", false);
    osc.eval("update('time-pos',20); advance(.2)");
    osc.expect("feedback.visible", false);
    osc.tick("messages.feedback('seek','5')");
    osc.expect("feedback.visible", true);
    assert!(osc.value("feedback.data").contains("+5s"));
    assert_eq!(osc.num("props['time-pos']"), 25.);
    osc.tick("events['playback-restart']()");
    assert!(osc.value("feedback.data").contains("00:25"));
    osc.tick("update('audio-delay',-.125)");
    assert!(osc.value("feedback.data").contains("-125 ms"));
    osc.eval("events['start-file'](); update('volume',90); advance(.2)");
    osc.expect("feedback.visible", false);
    assert_eq!(osc.eval("events.shutdown(); for _,v in pairs(enabled) do if v then return false end end; return true"),"true");
}
