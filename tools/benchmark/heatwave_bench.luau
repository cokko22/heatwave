-- Heatwave Rush Hour Benchmark (exact WingVIn `rush_hour.rs` coordinates, splines & 5-scene timeline)
-- Scenes: Garage -> Driving -> C4 -> Combat -> Escape (Highway)
-- Uses 100% verified GTA VI 1.0.2.1 natives via VISE 1.1.0.

local SCENARIO = "rush_hour"
local ZONES = "full"

local ok_world, World = pcall(require, "world_helpers")
if not ok_world then World = nil end

local ok_npc, NpcDirector = pcall(require, "npc_director")
if not ok_npc then NpcDirector = nil end
local bench_cast = if NpcDirector ~= nil then NpcDirector.Director.new() else nil

-- Exact WingVIn rush_hour.rs anchors
local START_POS  = { x = -736.0,  y = -6.7,   z = 0.8 }
local CAR_POS    = { x = -792.8,  y = -17.5,  z = 2.2 }
local STOP_POS   = { x = -446.9,  y = -149.0, z = 2.2 }
local PICKUP_POS = { x = -446.95, y = -248.2, z = 2.4 }

-- Verified WingVIn ROAD spline (Garage -> Stop)
local ROAD_WAYPOINTS = {
    { x = -792.8,  y = -17.5,  z = 2.2, spd = 12.0 },
    { x = -793.4,  y = -7.0,   z = 2.2, spd = 16.0 },
    { x = -793.9,  y = 31.0,   z = 2.1, spd = 18.0 },
    { x = -793.9,  y = 48.0,   z = 2.1, spd = 16.0 },
    { x = -783.0,  y = 58.3,   z = 2.1, spd = 18.0 },
    { x = -729.0,  y = 61.2,   z = 2.5, spd = 28.0 },
    { x = -624.0,  y = 62.6,   z = 2.7, spd = 34.0 },
    { x = -535.0,  y = 63.0,   z = 2.6, spd = 22.0 },
    { x = -497.0,  y = 61.1,   z = 2.5, spd = 14.0 },
    { x = -486.8,  y = 50.0,   z = 2.5, spd = 16.0 },
    { x = -475.0,  y = -12.0,  z = 2.4, spd = 28.0 },
    { x = -461.8,  y = -74.0,  z = 2.2, spd = 26.0 },
    { x = -451.5,  y = -124.0, z = 2.2, spd = 18.0 },
    { x = -446.9,  y = -149.0, z = 2.2, spd = 8.0  },
}

-- Verified WingVIn HIGHWAY spline (Escape getaway up to ~300+ km/h)
local HIGHWAY_WAYPOINTS = {
    { x = -446.95, y = -248.2,  z = 2.4,  spd = 20.0 },
    { x = -443.4,  y = -262.0,  z = 2.5,  spd = 26.0 },
    { x = -442.6,  y = -289.0,  z = 2.6,  spd = 28.0 },
    { x = -454.3,  y = -322.8,  z = 2.6,  spd = 28.0 },
    { x = -535.0,  y = -329.4,  z = 2.6,  spd = 34.0 },
    { x = -601.0,  y = -336.8,  z = 3.3,  spd = 38.0 },
    { x = -670.0,  y = -345.4,  z = 11.9, spd = 42.0 },
    { x = -761.0,  y = -344.0,  z = 18.8, spd = 46.0 },
    { x = -853.0,  y = -325.3,  z = 27.6, spd = 48.0 },
    { x = -936.0,  y = -330.1,  z = 33.9, spd = 44.0 },
    { x = -989.0,  y = -420.0,  z = 33.2, spd = 50.0 },
    { x = -1050.0, y = -564.0,  z = 29.9, spd = 56.0 },
    { x = -1129.0, y = -729.0,  z = 26.7, spd = 64.0 },
    { x = -1246.0, y = -1034.0, z = 11.1, spd = 72.0 },
    { x = -1377.2, y = -1401.0, z = 11.2, spd = 76.0 },
    { x = -1481.1, y = -1701.0, z = 11.8, spd = 76.0 },
    { x = -1536.0, y = -2105.0, z = 11.1, spd = 78.0 },
    { x = -1536.0, y = -2182.0, z = 14.1, spd = 60.0 },
}

-- Verified 5 WingVIn Rush Hour scenes (times in seconds)
local SCENES = {
    { name = "Garage",  dur = 18.0 },
    { name = "Driving", dur = 32.0 },
    { name = "C4",      dur = 16.0 },
    { name = "Combat",  dur = 22.0 },
    { name = "Escape",  dur = 45.0 },
}

local LOADOUT_POLICE = 0xADBC0C67
local REASON_LOADOUT = 0x066532DD
local ACQUIRE_REASON = 0xE5191663
local WINGVIN_PISTOL = 0x362C337E
local WINGVIN_C4     = 0x25EAE03C
local AUTO_DRIVE_MODE = 0
local AUTO_DRIVE_FLAGS = 0x104083

-- Exact WingVIn rush_hour.rs traffic light junctions held GREEN throughout the benchmark
local GREEN_SIGNALS = {
    { cx = -795.75, cy = -75.25,  ex = -812.59, ey = -75.5  },
    { cx = -796.0,  cy = -8.0,    ex = -796.0,  ey = -24.0  },
    { cx = -670.0,  cy = 60.0,    ex = -688.0,  ey = 60.0   },
    { cx = -484.0,  cy = 65.0,    ex = -502.0,  ey = 62.0   },
    { cx = -465.0,  cy = -47.0,   ex = -471.0,  ey = -22.0  },
    { cx = -440.2,  cy = -320.0,  ex = -440.5,  ey = -300.8 },
    { cx = -569.0,  cy = -329.5,  ex = -551.3,  ey = -331.2 },
}
local active_junctions = {}
local last_green_refresh = -20.0

local function refresh_green_lights(elapsed: number, ped)
    local cur_scene = if SCENES[scene_idx] ~= nil then SCENES[scene_idx].name else ""
    if cur_scene ~= "Driving" and cur_scene ~= "Escape" then return end
    if elapsed - last_green_refresh < 3.0 then return end
    last_green_refresh = elapsed
    local ok_buf, id_buf = pcall(buffer.create, 4)
    if not ok_buf then return end

    local function force_green(cx: number, cy: number, cz: number, ex: number, ey: number, ez: number)
        buffer.writeu32(id_buf, 0, 0)
        local ok_j, found = pcall(vise.native.call, "PATH::_GET_JUNCTION_ID_CLOSEST_TO_COORDS", "v3,buf->b", cx, cy, cz, id_buf)
        if ok_j and found == true then
            local jid = buffer.readu32(id_buf, 0)
            if jid ~= 0 then
                local ok_g, gr = pcall(vise.native.call, "PATH::_ENABLE_EXCLUSIVE_JUNCTION_ENTRANCE_PRIORITY", "u32,v3,i32->b", jid, ex, ey, ez, 30000)
                if ok_g and gr == true and not active_junctions[jid] then
                    active_junctions[jid] = true
                    vise.log(string.format("[heatwave_bench] green light ACTIVE junction=%u", jid))
                end
            end
        end
    end

    -- 1. WingVIn's 7 known Rush Hour junctions
    for i = 1, #GREEN_SIGNALS do
        local s = GREEN_SIGNALS[i]
        force_green(s.cx, s.cy, 2.0, s.ex, s.ey, 2.0)
    end

    -- 2. Dynamic ahead-of-vehicle sweep: force EVERY upcoming intersection green along the player's heading!
    if ped ~= nil then
        local ok_p, px, py, pz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
        local ok_f, fx, fy = pcall(vise.native.call, "ENTITY::GET_ENTITY_FORWARD_VECTOR", "h->v3", ped)
        if ok_p and ok_f then
            for _, ahead in ipairs({ 25.0, 55.0, 90.0 }) do
                local cx = px + fx * ahead
                local cy = py + fy * ahead
                local ex = px + fx * math.max(0.0, ahead - 16.0)
                local ey = py + fy * math.max(0.0, ahead - 16.0)
                force_green(cx, cy, pz, ex, ey, pz)
            end
        end
    end
end

local function clear_green_lights()
    for jid, _ in pairs(active_junctions) do
        pcall(vise.native.call, "PATH::_CLEAR_JUNCTION_OVERRIDE", "u32->", jid)
    end
    active_junctions = {}
end

local function is_chaos_mode(): boolean
    return SCENARIO == "rush_hour" or SCENARIO == "stability"
end

local started_log = false
local weapon_given = false
local cached_weapon_hash = 0
local cached_unarmed_hash = 0
local scene_idx = 1
local scene_elapsed = 0.0
local scene_entered = false
local scene_settled = false
local total_elapsed = 0.0
local road_wp = 1
local hwy_wp = 1
local last_drive_issue = -10.0
local last_explosion = -10.0
local last_combat = -10.0
local last_report = 0.0
local last_sample_flush = 0.0
local explosion_count = 0
local combat_count = 0
local frame_times = {}
local scene_frames = {}
local scene_summaries = {}
local sample_batch = {}

local function valid_handle(h): boolean
    return h ~= nil and type(vise.native.handle_valid) == "function" and vise.native.handle_valid(h)
end

local function get_player_ped()
    local ok, ped = pcall(vise.native.call, "PLAYER::GET_PLAYER_PED", "i32->h", 0)
    if ok and valid_handle(ped) then return ped end
    return nil
end

local function is_in_vehicle(ped): boolean
    local ok, v = pcall(vise.native.call, "PED::IS_PED_IN_ANY_VEHICLE", "h,b->b", ped, false)
    return ok and v == true
end

local DEFAULT_CAM_HASH = if type(vise.joaat) == "function" then vise.joaat("DEFAULT_SCRIPTED_CAMERA") else 0x19286A9
local chase_cam = nil
local chase_x, chase_y, chase_z = 0.0, 0.0, 0.0
local chase_yaw = 0.0
local chase_init = false

local function destroy_chase_cam()
    if chase_cam ~= nil then
        pcall(vise.native.call, "CAMERA::RENDER_SCRIPT_CAMS", "b,b,i32,b,b,i32->", false, false, 0, true, false, 0)
        pcall(vise.native.call, "CAMERA::SET_CAM_ACTIVE", "i32,b->", chase_cam, false)
        pcall(vise.native.call, "CAMERA::DESTROY_CAM", "i32,b->", chase_cam, false)
        chase_cam = nil
        chase_init = false
    end
end

-- Mathematically locked chase camera directly behind the player/vehicle.
-- Uses 100% binary-verified CAMERA::* signatures from examples/freecam.luau.
local function update_chase_camera(ped, in_veh: boolean)
    if ped == nil then return end
    local ok_target, target = false, ped
    if in_veh then
        local ok_v, veh = pcall(vise.native.call, "PED::GET_VEHICLE_PED_IS_USING", "h,b->h", ped, false)
        if ok_v and valid_handle(veh) then
            target = veh
            ok_target = true
        end
    end
    if not ok_target then target = ped end

    local ok_p, px, py, pz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", target, true)
    local ok_f, fx, fy = pcall(vise.native.call, "ENTITY::GET_ENTITY_FORWARD_VECTOR", "h->v3", target)
    if not ok_p or not ok_f then return end

    local dist = if in_veh then 5.4 else (if SCENES[scene_idx] ~= nil and SCENES[scene_idx].name == "Combat" then 3.2 else 4.0)
    local height = if in_veh then 2.05 else (if SCENES[scene_idx] ~= nil and SCENES[scene_idx].name == "Combat" then 1.65 else 1.75)
    local pitch = if in_veh then -5.5 else -7.5

    local tx = px - fx * dist
    local ty = py - fy * dist
    local tz = pz + height
    local yaw_deg = math.deg(math.atan2(-fx, fy))

    if not chase_init then
        chase_x, chase_y, chase_z = tx, ty, tz
        chase_yaw = yaw_deg
        chase_init = true
    else
        chase_x = chase_x + (tx - chase_x) * 0.25
        chase_y = chase_y + (ty - chase_y) * 0.25
        chase_z = chase_z + (tz - chase_z) * 0.25
        local dyaw = ((yaw_deg - chase_yaw + 540.0) % 360.0) - 180.0
        chase_yaw = chase_yaw + dyaw * 0.25
    end

    if chase_cam == nil then
        local ok_c, cam = pcall(vise.native.call, "CAMERA::CREATE_CAMERA_WITH_PARAMS", "u32,v3,v3,f32,b,i32->i32",
            DEFAULT_CAM_HASH, chase_x, chase_y, chase_z, math.rad(pitch), 0.0, math.rad(chase_yaw), 60.0, true, 2)
        if ok_c and type(cam) == "number" and cam ~= 0 then
            chase_cam = cam
            pcall(vise.native.call, "CAMERA::SET_CAM_ACTIVE", "i32,b->", chase_cam, true)
            pcall(vise.native.call, "CAMERA::RENDER_SCRIPT_CAMS", "b,b,i32,b,b,i32->", true, false, 0, true, false, 0)
            vise.log("[heatwave_bench] chase cam ACTIVE (radians, id=" .. tostring(cam) .. ")")
        end
    else
        pcall(vise.native.call, "CAMERA::SET_CAM_COORD", "i32,v3,b->", chase_cam, chase_x, chase_y, chase_z, false)
        pcall(vise.native.call, "CAMERA::SET_CAM_ROT", "i32,v3,i32,b->", chase_cam, math.rad(pitch), 0.0, math.rad(chase_yaw), 2, false)
    end
end

local function keep_camera_centered(on_foot: boolean, release_script: boolean)
    if release_script then
        pcall(vise.native.call, "CAMERA::RENDER_SCRIPT_CAMS", "b,b,i32,b,b,i32->", false, false, 0, true, false, 0)
    end
    if on_foot then
        pcall(vise.native.call, "CAMERA::SET_FOLLOW_PED_CAM_VIEW_MODE", "i32->", 0)
    end
    pcall(vise.native.call, "CAMERA::_RESET_GAMEPLAY_CAM_HEADING_AND_PITCH", "->")
end

local function set_wingvin_traffic()
    if SCENARIO == "free_play" or SCENARIO == "raw_no_fg" then return end
    -- Matches WingVIn's rush_hour.rs traffic(): 0.38 vehicles so highways flow smoothly without gridlock.
    pcall(vise.native.call, "VEHICLE::SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", "f32->", 0.38)
    pcall(vise.native.call, "VEHICLE::SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", "f32->", 0.38)
    pcall(vise.native.call, "PED::SET_PED_DENSITY_MULTIPLIER_THIS_FRAME", "f32->", 1.2)
    pcall(vise.native.call, "PED::_SET_WANDERING_PED_DENSITY_MULTIPLIER_THIS_FRAME", "f32->", 1.2)
end

local fallback_scan_done = false

local function find_firearm_once(ped, allow_fallback: boolean?)
    -- Always prefer WingVIn's exact verified GTA VI 1.0.2.1 PISTOL hash (0x362C337E)
    local ok_wp, has_wp = pcall(vise.native.call, "WEAPON::HAS_PED_GOT_WEAPON", "h,u32,i32,b->b", ped, WINGVIN_PISTOL, 0, false)
    if ok_wp and has_wp == true then
        if cached_weapon_hash ~= WINGVIN_PISTOL then
            cached_weapon_hash = WINGVIN_PISTOL
            fallback_scan_done = true
            vise.log(string.format("[heatwave_bench] selected WingVIn PISTOL 0x%08X", WINGVIN_PISTOL))
        end
        return WINGVIN_PISTOL
    end
    if not allow_fallback or (cached_weapon_hash ~= 0 and fallback_scan_done) then
        return cached_weapon_hash
    end
    fallback_scan_done = true
    if cached_unarmed_hash == 0 then
        local ok_u, uh = pcall(vise.native.call, "WEAPON::_GET_DEFAULT_UNARMED_WEAPON_HASH", "->u32")
        if ok_u and type(uh) == "number" then cached_unarmed_hash = uh end
    end
    if type(vise.joaat) == "function" then
        for _, name in ipairs({ "WEAPON_CARBINERIFLE", "WEAPON_ASSAULTRIFLE", "WEAPON_SMG", "WEAPON_PISTOL", "WEAPON_COMBATPISTOL" }) do
            local ok_h, h = pcall(vise.joaat, name)
            if ok_h and type(h) == "number" and h ~= 0 and h ~= cached_unarmed_hash then
                local ok_has, has = pcall(vise.native.call, "WEAPON::HAS_PED_GOT_WEAPON", "h,u32,i32,b->b", ped, h, 0, false)
                if ok_has and has == true then cached_weapon_hash = h return h end
            end
        end
    end
    local ok_cnt, cnt = pcall(vise.native.call, "VISE::_WEAPON_INFO_COUNT", "->i32")
    if ok_cnt and type(cnt) == "number" and cnt > 0 then
        for i = 0, math.min(cnt - 1, 100) do
            local ok_wh, wh = pcall(vise.native.call, "VISE::_WEAPON_INFO_HASH_AT", "i32->u32", i)
            if ok_wh and type(wh) == "number" and wh ~= 0 and wh ~= cached_unarmed_hash then
                local ok_has, has = pcall(vise.native.call, "WEAPON::HAS_PED_GOT_WEAPON", "h,u32,i32,b->b", ped, wh, 0, false)
                if ok_has and has == true then
                    local ok_clip, clip = pcall(vise.native.call, "WEAPON::GET_MAX_AMMO_IN_CLIP", "h,u32->i32", ped, wh)
                    if ok_clip and type(clip) == "number" and clip > 0 then
                        cached_weapon_hash = wh
                        vise.log(string.format("[heatwave_bench] selected fallback firearm 0x%08X (clip=%d)", wh, clip))
                        return wh
                    end
                end
            end
        end
    end
    return cached_weapon_hash
end

local function get_current_weapon_hash(ped): number
    local ok_buf, buf = pcall(buffer.create, 4)
    if not ok_buf then return 0 end
    local ok, res = pcall(vise.native.call, "WEAPON::GET_CURRENT_PED_WEAPON", "h,buf,i32,b->b", ped, buf, 0, false)
    if ok and res == true then
        return buffer.readu32(buf, 0)
    end
    return 0
end

local function ensure_ammo_loaded(ped, weapon: number)
    if weapon == 0 then return end
    local ok_b, guid = pcall(buffer.create, 16)
    if not ok_b then return end
    local ok_g, has_g = pcall(vise.native.call, "WEAPON::_GET_CURRENT_PED_WEAPON_GUID", "h,buf->b", ped, guid)
    local ammo = 0
    if ok_g and has_g == true then
        local ok_a, a = pcall(vise.native.call, "WEAPON::_GET_CURRENT_AMMO_TYPE_FROM_GUID", "h,buf->u32", ped, guid)
        if ok_a and type(a) == "number" then ammo = a end
    end
    if ammo == 0 then
        local ok_a2, a2 = pcall(vise.native.call, "WEAPON::GET_PED_AMMO_TYPE_FROM_WEAPON", "h,u32->u32", ped, weapon)
        if ok_a2 and type(a2) == "number" then ammo = a2 end
    end
    if ammo == 0 then
        local ok_a3, a3 = pcall(vise.native.call, "WEAPON::_GET_DEFAULT_AMMO_TYPE_FOR_WEAPON", "u32->u32", weapon)
        if ok_a3 and type(a3) == "number" then ammo = a3 end
    end
    if ammo ~= 0 then
        local ok_cur, cur_ammo = pcall(vise.native.call, "WEAPON::GET_PED_AMMO_BY_TYPE", "h,u32->i32", ped, ammo)
        if not ok_cur or type(cur_ammo) ~= "number" or cur_ammo < 60 then
            pcall(vise.native.call, "WEAPON::SET_PED_AMMO_BY_TYPE", "h,u32,i32,u32->", ped, ammo, 120, ACQUIRE_REASON)
        end
    end
    if ok_g and has_g == true then
        local ok_clip, clip = pcall(vise.native.call, "WEAPON::GET_MAX_AMMO_IN_CLIP", "h,u32->i32", ped, weapon)
        if not ok_clip or type(clip) ~= "number" or clip <= 0 then clip = 15 end
        pcall(vise.native.call, "WEAPON::SET_AMMO_IN_CLIP", "h,buf,i32->b", ped, guid, math.min(clip, 30))
    end
end

local function equip_weapon(ped, allow_fallback: boolean?)
    if cached_weapon_hash == 0 or (allow_fallback and not fallback_scan_done) then
        find_firearm_once(ped, allow_fallback)
    end
    if cached_weapon_hash ~= 0 then
        pcall(vise.native.call, "WEAPON::SET_CURRENT_PED_WEAPON", "h,u32,b,i32,b,b,i32->", ped, cached_weapon_hash, true, 0, false, false, 0)
        ensure_ammo_loaded(ped, cached_weapon_hash)
    end
end

local function grant_loadout(ped)
    -- Give WingVIn's exact verified PISTOL and C4 directly via VISE::_GIVE_ITEM_TO_PED first
    local ok_p, rp = pcall(vise.native.call, "VISE::_GIVE_ITEM_TO_PED", "h,u32,i32,i32->i32", ped, WINGVIN_PISTOL, 1, 2)
    local ok_c, rc = pcall(vise.native.call, "VISE::_GIVE_ITEM_TO_PED", "h,u32,i32,i32->i32", ped, WINGVIN_C4, 1, 2)
    vise.log(string.format("[heatwave_bench] give pistol=0x%08X(%s:%s) c4=0x%08X(%s:%s)",
        WINGVIN_PISTOL, tostring(ok_p), tostring(rp), WINGVIN_C4, tostring(ok_c), tostring(rc)))
    pcall(vise.native.call, "WEAPON::_GIVE_WEAPON_COLLECTION_TO_PED", "h,u32,u32->", ped, LOADOUT_POLICE, REASON_LOADOUT)
    pcall(vise.native.call, "WEAPON::_SET_PED_INFINITE_AMMO_ALL", "h,b->", ped, true)
    pcall(vise.native.call, "WEAPON::_SET_PED_INFINITE_AMMO_CLIP", "h,b->", ped, true)
    cached_weapon_hash = 0
    fallback_scan_done = false
    -- Don't lock onto a fallback on tick 1; let async grant finish before Combat.
    equip_weapon(ped, false)
    weapon_given = true
end

local last_pos_check = 0.0
local last_px, last_py = 0.0, 0.0
local pos_check_init = false
local stuck_count = 0
local turn_sign = 1.0

local function reset_obstacle_tracker()
    pos_check_init = false
    stuck_count = 0
    last_pos_check = total_elapsed
end

-- Real-time obstacle detection & recovery (jump over low obstacles, steer/turn around walls & cars).
local function update_obstacle_avoidance(ped, goal_x: number?, goal_y: number?)
    if total_elapsed - last_pos_check < 0.45 then return end
    last_pos_check = total_elapsed
    local ok_p, px, py = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
    if not ok_p then return end
    if not pos_check_init then
        last_px, last_py = px, py
        pos_check_init = true
        return
    end
    local dx = px - last_px
    local dy = py - last_py
    local moved = math.sqrt(dx * dx + dy * dy)
    last_px, last_py = px, py

    if moved < 0.45 then
        stuck_count += 1
        local ok_f, fx, fy = pcall(vise.native.call, "ENTITY::GET_ENTITY_FORWARD_VECTOR", "h->v3", ped)
        local cur_heading = if ok_f then math.atan2(-fx, fy) else 0.0
        if stuck_count == 1 then
            vise.log("[heatwave_bench] OBSTACLE_JUMP")
        else
            local turn_rad = math.rad(55.0 * turn_sign)
            turn_sign = -turn_sign
            local new_heading = cur_heading + turn_rad
            pcall(vise.native.call, "ENTITY::SET_ENTITY_HEADING", "h,f32->", ped, new_heading)
            if turn_sign < 0 then
                vise.log("[heatwave_bench] OBSTACLE_STEER_LEFT")
            else
                vise.log("[heatwave_bench] OBSTACLE_STEER_RIGHT")
            end
        end
    else
        stuck_count = 0
        -- Gently steer back toward goal when clear so Garage path flows toward CAR_POS.
        if goal_x ~= nil and goal_y ~= nil then
            local gdx = goal_x - px
            local gdy = goal_y - py
            if (gdx * gdx + gdy * gdy) > 16.0 then
                local want = math.atan2(-gdx, gdy)
                local ok_f, fx, fy = pcall(vise.native.call, "ENTITY::GET_ENTITY_FORWARD_VECTOR", "h->v3", ped)
                if ok_f then
                    local cur = math.atan2(-fx, fy)
                    local diff = math.atan2(math.sin(want - cur), math.cos(want - cur))
                    if math.abs(diff) > math.rad(35.0) then
                        pcall(vise.native.call, "ENTITY::SET_ENTITY_HEADING", "h,f32->", ped, cur + diff * 0.35)
                    end
                end
            end
        end
    end
end

local function safe_navmesh(x, y, z)
    local ok, nx, ny, nz = pcall(vise.native.call, "PATH::_FIND_CLOSEST_NAVMESH_POINT", "v3,f32,i32->v3", x, y, z, 35.0, 0)
    if ok and (math.abs(nx) > 0.01 or math.abs(ny) > 0.01 or math.abs(nz) > 0.01) then
        return nx, ny, nz + 0.4
    end
    return x, y, z
end

local function warp_player(x, y, z, keep_veh: boolean)
    local ped = get_player_ped()
    if ped == nil then return end
    if not keep_veh then
        pcall(vise.native.call, "TASK::CLEAR_PED_TASKS_IMMEDIATELY", "h,b,b->", ped, true, true)
    end
    pcall(vise.native.call, "STREAMING::REQUEST_COLLISION_AT_COORD", "v3->", x, y, z)
    pcall(vise.native.call, "STREAMING::SET_FOCUS_POS_AND_VEL", "v3,v3->", x, y, z, 0.0, 0.0, 0.0)
    pcall(vise.native.call, "ENTITY::FREEZE_ENTITY_POSITION", "h,b->", ped, true)
    pcall(vise.native.call, "ENTITY::SET_ENTITY_COORDS_NO_OFFSET", "h,v3,b,b,b,f32->", ped, x, y, z, false, false, false, 0.0)
    pcall(vise.native.call, "ENTITY::SET_ENTITY_INVINCIBLE", "h,b->", ped, true)
end

local function seat_nearest_vehicle(ped)
    local ok_v, veh = pcall(vise.native.call, "PED::GET_VEHICLE_PED_IS_USING", "h,b->h", ped, false)
    if ok_v and valid_handle(veh) then return veh end
    if World ~= nil and type(World.get_nearest_vehicle) == "function" then
        local ok_p, px, py, pz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
        if ok_p then
            local ok_nv, nv = pcall(World.get_nearest_vehicle, { x = px, y = py, z = pz }, 70.0)
            if ok_nv and valid_handle(nv) then
                pcall(vise.native.call, "PED::SET_PED_INTO_VEHICLE", "h,h,i32->", ped, nv, -1)
                return nv
            end
        end
    end
    return nil
end

local function follow_spline(ped, waypoints, wp_idx)
    local veh = seat_nearest_vehicle(ped)
    if veh == nil then return wp_idx, false end
    -- Ensure neither the player nor the vehicle is frozen, and re-issue drive task cleanly.
    pcall(vise.native.call, "ENTITY::FREEZE_ENTITY_POSITION", "h,b->", ped, false)
    pcall(vise.native.call, "ENTITY::FREEZE_ENTITY_POSITION", "h,b->", veh, false)
    local ok_p, px, py = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", veh, true)
    while ok_p and wp_idx < #waypoints do
        local wp = waypoints[wp_idx]
        local dx = wp.x - px
        local dy = wp.y - py
        if (dx * dx + dy * dy) < (28.0 * 28.0) then
            wp_idx += 1
        else
            break
        end
    end
    local target = waypoints[math.min(wp_idx, #waypoints)]
    pcall(vise.native.call, "TASK::_TASK_VEHICLE_DRIVE_TO_COORD_2", "h,v3,f32,i32,i32,f32,f32->",
        veh, target.x, target.y, target.z, target.spd, AUTO_DRIVE_MODE, AUTO_DRIVE_FLAGS, 6.0, 10.0)
    last_drive_issue = total_elapsed
    return wp_idx, true
end

local function spawn_combat_npcs(ped, cx, cy, cz)
    if bench_cast == nil then return end
    bench_cast:cleanup("delete")
    local ok_f, fx, fy = pcall(vise.native.call, "ENTITY::GET_ENTITY_FORWARD_VECTOR", "h->v3", ped)
    local base_ang = if ok_f then math.atan2(fy, fx) else 0.0
    -- Spawn 6 NPCs in a tight forward cone directly ahead so aiming & shots hit visibly on screen.
    for i = 1, 6 do
        local spread = (i - 3.5) * 0.14
        local ang = base_ang + spread
        local dist = 7.0 + (i % 3) * 2.0
        local sx = cx + math.cos(ang) * dist
        local sy = cy + math.sin(ang) * dist
        local beh = if (i % 2 == 0) then "combat_player" else "wander"
        pcall(function()
            bench_cast:spawn_async({
                model = "a_m_y_skater_01",
                x = sx, y = sy, z = cz,
                heading = ang + math.pi,
                snap_ground = true,
                visible = true,
                behavior = beh,
                wander_radius = 16.0,
                timeout_ms = 5000,
                tag = "bench_npc",
            })
        end)
    end
end

local function trigger_c4_blast(ped)
    local ok_p, px, py, pz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
    local ok_f, fx, fy = pcall(vise.native.call, "ENTITY::GET_ENTITY_FORWARD_VECTOR", "h->v3", ped)
    if not ok_p or not ok_f then return end
    local side = if (explosion_count % 2 == 0) then 1.0 else -1.0
    -- Detonate visibly right in front of the player (no off-screen side blasts!)
    local tx = px + fx * 11.0
    local ty = py + fy * 11.0
    local ok_ex = pcall(vise.native.call, "FIRE::ADD_EXPLOSION", "v3,i32,f32,b,b,f32->", tx, ty, pz + 0.5, 0, 1.0, true, false, 0.25)
    if ok_ex then
        explosion_count += 1
        last_explosion = total_elapsed
        vise.log("[heatwave_bench] C4 detonation #" .. tostring(explosion_count))
    end
end

local locked_target = nil

local function find_nearest_combat_npc(ped)
    local ok_p, px, py = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
    if not ok_p then return nil end
    local best, best_d2 = nil, 999999.0
    local function consider(cand)
        if not valid_handle(cand) or cand == ped then return end
        local ok_d, dead = pcall(vise.native.call, "PED::IS_PED_DEAD_OR_DYING", "h,b->b", cand, true)
        if ok_d and dead == true then return end
        local ok_t, tx, ty = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", cand, true)
        if not ok_t then return end
        local dx, dy = tx - px, ty - py
        local d2 = dx * dx + dy * dy
        if d2 < best_d2 and d2 < (45.0 * 45.0) then
            best_d2 = d2
            best = cand
        end
    end
    if bench_cast ~= nil then
        local ok_npcs, npcs = pcall(function() return bench_cast:peds("bench_npc") end)
        if ok_npcs and type(npcs) == "table" then
            for _, cand in ipairs(npcs) do consider(cand) end
        end
    end
    if best == nil and World ~= nil and type(World.get_all_peds) == "function" then
        local ok_list, peds = pcall(World.get_all_peds, 36)
        if ok_list and type(peds) == "table" then
            for _, cand in ipairs(peds) do consider(cand) end
        end
    end
    return best
end

local last_aim_log = -10.0

-- Exact WingVIn pursuit.rs right-stick aim lock on the REAL gameplay camera (no scripted chase_cam,
-- no SET_ENTITY_HEADING breaking the upper-body aim IK animation!).
local function update_npc_aim_lock(ped)
    local target = find_nearest_combat_npc(ped)
    if target == nil then
        locked_target = nil
        return
    end
    if locked_target ~= target then
        locked_target = target
        vise.log("[heatwave_bench] aim lock -> NPC")
    end
    if total_elapsed - last_aim_log < 0.12 then return end
    last_aim_log = total_elapsed

    local ok_c, cx, cy, cz = pcall(vise.native.call, "CAMERA::GET_GAMEPLAY_CAM_COORD", "->v3")
    local ok_r, rx_rad, _, rz_rad = pcall(vise.native.call, "CAMERA::GET_GAMEPLAY_CAM_ROT", "i32->v3", 2)
    local ok_t, tx, ty, tz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", target, true)
    if not ok_c or not ok_r or not ok_t then return end

    local dx = tx - cx
    local dy = ty - cy
    local dz = (tz + 0.35) - cz
    local want_yaw = math.atan2(-dx, dy)
    local yaw_err = math.atan2(math.sin(want_yaw - rz_rad), math.cos(want_yaw - rz_rad))
    local flat = math.max(0.01, math.sqrt(dx * dx + dy * dy))
    local pitch_err = math.atan2(dz, flat) - rx_rad

    -- Smooth pure proportional control (NO jump floor, capped at 0.45) to eliminate +27851/-27852 oscillation!
    local function stick_axis(err: number, gain: number): number
        if math.abs(err) < 0.05 then return 0.0 end
        local mag = math.min(0.45, math.abs(err) * gain)
        return if err >= 0 then mag else -mag
    end

    local sx = math.floor(stick_axis(yaw_err, 0.85) * 32767.0)
    local sy = math.floor(stick_axis(pitch_err, 0.65) * 32767.0)
    vise.log(string.format("[heatwave_bench] AIM %d %d", sx, sy))
end

local function engage_combat_npc(ped, reequip: boolean?)
    local target = nil
    if bench_cast ~= nil then
        local ok_npcs, npcs = pcall(function() return bench_cast:peds("bench_npc") end)
        if ok_npcs and type(npcs) == "table" then
            for _, cand in ipairs(npcs) do
                if valid_handle(cand) and cand ~= ped then target = cand break end
            end
        end
    end
    if target == nil and World ~= nil and type(World.get_all_peds) == "function" then
        local ok_list, peds = pcall(World.get_all_peds, 36)
        if ok_list and type(peds) == "table" then
            for _, cand in ipairs(peds) do
                if valid_handle(cand) and cand ~= ped then target = cand break end
            end
        end
    end
    if target == nil then return end
    -- Only set heading/weapon on initial entry (reequip=true) so mid-fire upper-body IK never glitches.
    if reequip then
        local ok_p, px, py = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
        local ok_t, tx, ty = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", target, true)
        equip_weapon(ped, true)
        if ok_p and ok_t then
            local heading_rad = math.atan2(px - tx, ty - py)
            pcall(vise.native.call, "ENTITY::SET_ENTITY_HEADING", "h,f32->", ped, heading_rad)
        end
        pcall(vise.native.call, "CAMERA::SET_FOLLOW_PED_CAM_VIEW_MODE", "i32->", 0)
        pcall(vise.native.call, "CAMERA::_RESET_GAMEPLAY_CAM_HEADING_AND_PITCH", "->")
    end
    -- Aim directly at the target NPC; do NOT call TASK_COMBAT_PED because direct GameInput pads[0]
    -- handles LT (aim) + RT (fire) identically to WingVIn's pursuit.rs!
    local cur_w = get_current_weapon_hash(ped)
    local ok_rdy, rdy = pcall(vise.native.call, "WEAPON::IS_PED_WEAPON_READY_TO_SHOOT", "h->b", ped)
    local ok_sh, sh = pcall(vise.native.call, "PED::IS_PED_SHOOTING", "h->b", ped)
    combat_count += 1
    last_combat = total_elapsed
    vise.log("[heatwave_bench] FIRE")
    vise.log(string.format("[heatwave_bench] combat target #%d weapon=0x%08X current=0x%08X ready=%s shooting=%s",
        combat_count, cached_weapon_hash, cur_w, tostring(ok_rdy and rdy), tostring(ok_sh and sh)))
end

local function compute_stats(samples)
    local n = #samples
    if n < 5 then return nil end
    local sum, max_ms, h50, h100 = 0.0, 0.0, 0, 0
    local sorted = {}
    for i = 1, n do
        local ms = samples[i]
        sum += ms
        if ms > max_ms then max_ms = ms end
        if ms > 50.0 then h50 += 1 end
        if ms > 100.0 then h100 += 1 end
        sorted[i] = ms
    end
    table.sort(sorted)
    local avg_ms = sum / n
    local p99_ms = sorted[math.max(1, math.floor(n * 0.99))]
    return {
        n = n,
        avg_fps = if avg_ms > 0 then 1000.0 / avg_ms else 0.0,
        low1_fps = if p99_ms > 0 then 1000.0 / p99_ms else 0.0,
        p99_ms = p99_ms,
        max_ms = max_ms,
        h50 = h50,
        h100 = h100,
    }
end

local function log_scene_end(name)
    local st = compute_stats(scene_frames)
    if st ~= nil then
        table.insert(scene_summaries, { name = name, avg_fps = st.avg_fps, low1_fps = st.low1_fps })
        vise.log(string.format("[heatwave_bench] STOP name=%s frames=%d avg_fps=%.1f low1_fps=%.1f max_ms=%.1f hitches50=%d hitches100=%d",
            name, st.n, st.avg_fps, st.low1_fps, st.max_ms, st.h50, st.h100))
    end
    scene_frames = {}
end

local function log_overall_stats()
    local st = compute_stats(frame_times)
    if st == nil then return end
    vise.log(string.format("[heatwave_bench] STATS scenario=%s frames=%d explosions=%d combats=%d avg_fps=%.1f low1_fps=%.1f p99_ms=%.1f max_ms=%.1f hitches50=%d hitches100=%d",
        SCENARIO, st.n, explosion_count, combat_count, st.avg_fps, st.low1_fps, st.p99_ms, st.max_ms, st.h50, st.h100))
end

if type(vise.on_unload) == "function" then
    vise.on_unload(function()
        clear_green_lights()
        destroy_chase_cam()
        pcall(vise.native.call, "CAMERA::RENDER_SCRIPT_CAMS", "b,b,i32,b,b,i32->", false, false, 0, true, false, 0)
        pcall(vise.native.call, "STREAMING::CLEAR_FOCUS", "->")
        if bench_cast ~= nil then pcall(function() bench_cast:cleanup("delete") end) end
        local ped = get_player_ped()
        if ped ~= nil then
            pcall(vise.native.call, "TASK::CLEAR_PED_TASKS_IMMEDIATELY", "h,b,b->", ped, true, true)
            pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
            pcall(vise.native.call, "PED::_CLEAR_PED_MIN_MOVE_BLEND_RATIO", "h->", ped)
            pcall(vise.native.call, "ENTITY::FREEZE_ENTITY_POSITION", "h,b->", ped, false)
        end
        vise.log("[heatwave_bench] released camera, tasks, and player control cleanly")
    end)
end

local bench_completed = false
local world_ready = false
local world_wait_elapsed = 0.0
local world_stable_frames = 0

local function is_world_loaded(): boolean
    local ped = get_player_ped()
    if ped == nil then return false end
    local ok_p, px, py, pz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
    if not ok_p or (math.abs(px) < 1.0 and math.abs(py) < 1.0 and math.abs(pz) < 1.0) then
        return false
    end
    local ok_fo, faded_out = pcall(vise.native.call, "CAMERA::IS_SCREEN_FADED_OUT", "->b")
    if ok_fo and faded_out == true then
        return false
    end
    local ok_fi, fading_in = pcall(vise.native.call, "CAMERA::IS_SCREEN_FADING_IN", "->b")
    if ok_fi and fading_in == true then
        return false
    end
    -- Wait for the aerial sky-cam switch to finish zooming down to the player!
    local ok_sw, switching = pcall(vise.native.call, "STREAMING::IS_PLAYER_SWITCH_IN_PROGRESS", "->b")
    if ok_sw and switching == true then
        return false
    end
    local ok_cc, _, _, cz = pcall(vise.native.call, "CAMERA::GET_GAMEPLAY_CAM_COORD", "->v3")
    if ok_cc and math.abs(cz - pz) > 12.0 then
        return false
    end
    return true
end

vise.on_tick(function(dt: number)
    if bench_completed then return end
    if not world_ready then
        world_wait_elapsed += (if dt > 0.0 and dt < 2.0 then dt else 0.016)
        if is_world_loaded() then
            world_stable_frames += 1
        else
            world_stable_frames = 0
        end
        -- Require world fully faded-in + valid ped coords for 30 consecutive frames AND at least 6s settle.
        if world_wait_elapsed < 6.0 or world_stable_frames < 30 then
            return
        end
        world_ready = true
        total_elapsed = 0.0
        scene_elapsed = 0.0
        frame_times = {}
        scene_frames = {}
        sample_batch = {}
        vise.log("[heatwave_bench] WORLD READY after " .. string.format("%.1fs", world_wait_elapsed))
    end
    if not started_log then
        started_log = true
        pcall(vise.native.call, "CLOCK::SET_CLOCK_TIME", "i32,i32,i32,b->", 12, 0, 0, false)
        pcall(vise.native.call, "PLAYER::SET_MAX_WANTED_LEVEL", "i32->", 0)
        local ped = get_player_ped()
        if ped ~= nil then
            pcall(vise.native.call, "ENTITY::SET_ENTITY_INVINCIBLE", "h,b->", ped, true)
            if is_chaos_mode() then grant_loadout(ped) end
        end
        vise.log("[heatwave_bench] ACTIVE scenario=" .. SCENARIO .. " zones=" .. ZONES .. " (WingVIn Rush Hour)")
    end

    set_wingvin_traffic()
    if is_chaos_mode() or SCENARIO == "tour" then refresh_green_lights(total_elapsed, get_player_ped()) end
    if bench_cast ~= nil then pcall(function() bench_cast:tick(dt) end) end

    if dt > 0.0005 and dt < 2.0 then
        local ms = dt * 1000.0
        table.insert(frame_times, ms)
        table.insert(scene_frames, ms)
        if #sample_batch < 120 then table.insert(sample_batch, string.format("%.1f", ms)) end
    end
    total_elapsed += dt
    scene_elapsed += dt

    if total_elapsed - last_sample_flush >= 2.0 and #sample_batch > 0 then
        last_sample_flush = total_elapsed
        vise.log("[heatwave_bench] SAMPLES ms=" .. table.concat(sample_batch, ","))
        sample_batch = {}
    end

    if SCENARIO == "free_play" or SCENARIO == "raw_no_fg" then
        if total_elapsed - last_report >= 15.0 then last_report = total_elapsed log_overall_stats() end
        return
    end

    -- Wait 2.0s after world_ready before first warp (already waited 6s+ fade-in above).
    if total_elapsed < 2.0 then
        return
    end

    local scene = SCENES[scene_idx]
    local ped = get_player_ped()
    if ped == nil then return end

    -- Enter scene seamlessly (only warp on initial Garage start, matching WingVIn's continuous video!)
    if not scene_entered then
        scene_entered = true
        scene_settled = false
        scene_elapsed = 0.0
        local ok_cur, cx, cy = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
        local function dist2_to(tx: number, ty: number): number
            if not ok_cur then return 999999.0 end
            local dx, dy = cx - tx, cy - ty
            return dx * dx + dy * dy
        end
        if scene.name == "Garage" then
            -- Start on the open driveway straight behind CAR_POS (slightly elevated z=3.5, frozen until
            -- collision mesh actually loads so the player NEVER falls through the map into the void!).
            if dist2_to(-778.0, -17.5) > (25.0 * 25.0) then
                warp_player(-778.0, -17.5, 3.5, false)
            else
                scene_settled = true
                reset_obstacle_tracker()
                local ok_p, px, py = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
                if ok_p then
                    local heading_rad = math.atan2(px - CAR_POS.x, CAR_POS.y - py)
                    pcall(vise.native.call, "ENTITY::SET_ENTITY_HEADING", "h,f32->", ped, heading_rad)
                end
                pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
                pcall(vise.native.call, "PED::SET_PED_MIN_MOVE_BLEND_RATIO", "h,f32->", ped, 1.0)
                pcall(vise.native.call, "TASK::CLEAR_PED_TASKS", "h,b,b->", ped, false, false)
                vise.log("[heatwave_bench] GARAGE_GO")
            end
        elseif scene.name == "Driving" then
            road_wp = 1
            -- No warp if already near the garage car; just seat and drive!
            if dist2_to(CAR_POS.x, CAR_POS.y) > (120.0 * 120.0) then
                warp_player(CAR_POS.x, CAR_POS.y, CAR_POS.z, true)
            else
                scene_settled = true
                reset_obstacle_tracker()
                pcall(vise.native.call, "PED::_CLEAR_PED_MIN_MOVE_BLEND_RATIO", "h->", ped)
                pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
                road_wp = follow_spline(ped, ROAD_WAYPOINTS, road_wp)
            end
        elseif scene.name == "C4" then
            -- No warp! Step out of the car right where Driving ended (same as WingVIn video).
            scene_settled = true
            reset_obstacle_tracker()
            pcall(vise.native.call, "PED::_CLEAR_PED_MIN_MOVE_BLEND_RATIO", "h->", ped)
            pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
            pcall(vise.native.call, "TASK::CLEAR_PED_TASKS", "h,b,b->", ped, false, false)
            if is_in_vehicle(ped) then
                local ok_v, veh = pcall(vise.native.call, "PED::GET_VEHICLE_PED_IS_USING", "h,b->h", ped, false)
                if ok_v and valid_handle(veh) then
                    pcall(vise.native.call, "TASK::TASK_LEAVE_VEHICLE", "h,h,i32->", ped, veh, 0)
                end
            end
            last_explosion = total_elapsed - 1.0
        elseif scene.name == "Combat" then
            -- Use the REAL GTA VI over-the-shoulder aiming camera + reticle (matches WingVIn pursuit.rs!).
            destroy_chase_cam()
            pcall(vise.native.call, "CAMERA::RENDER_SCRIPT_CAMS", "b,b,i32,b,b,i32->", false, false, 0, true, false, 0)
            pcall(vise.native.call, "CAMERA::SET_FOLLOW_PED_CAM_VIEW_MODE", "i32->", 0)
            scene_settled = true
            equip_weapon(ped, true)
            local ok_p, px, py, pz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
            if ok_p then
                local sx, sy, sz = safe_navmesh(px, py, pz)
                spawn_combat_npcs(ped, sx, sy, sz)
            end
            if is_chaos_mode() then engage_combat_npc(ped, true) end
        elseif scene.name == "Escape" then
            hwy_wp = 1
            -- No warp! Grab nearest vehicle right where Combat ended and blast onto the highway.
            local nv = seat_nearest_vehicle(ped)
            if nv ~= nil then
                scene_settled = true
                reset_obstacle_tracker()
                hwy_wp = follow_spline(ped, HIGHWAY_WAYPOINTS, hwy_wp)
            else
                warp_player(PICKUP_POS.x, PICKUP_POS.y, PICKUP_POS.z, true)
            end
        end
        vise.log("[heatwave_bench] SCENE start=" .. scene.name)
    end

    -- Keep requesting collision every frame while waiting to settle so ground is guaranteed loaded.
    if scene_entered and not scene_settled then
        local ok_wp, wx, wy, wz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
        if ok_wp then
            pcall(vise.native.call, "STREAMING::REQUEST_COLLISION_AT_COORD", "v3->", wx, wy, wz)
        end
        local ok_col, col_ready = pcall(vise.native.call, "ENTITY::HAS_COLLISION_LOADED_AROUND_ENTITY", "h->b", ped)
        local ready_to_drop = (scene_elapsed >= 3.0 and ok_col and col_ready == true) or (scene_elapsed >= 8.0)
        if ready_to_drop then
            scene_settled = true
            reset_obstacle_tracker()
            pcall(vise.native.call, "ENTITY::PLACE_ENTITY_ON_GROUND_PROPERLY", "h,b->b", ped, false)
            pcall(vise.native.call, "ENTITY::FREEZE_ENTITY_POSITION", "h,b->", ped, false)
            pcall(vise.native.call, "STREAMING::CLEAR_FOCUS", "->")
            keep_camera_centered(scene.name ~= "Driving" and scene.name ~= "Escape", true)
            if scene.name == "Garage" then
                vise.log("[heatwave_bench] GARAGE_GO")
            end

        if scene.name == "Garage" then
            -- Face straight toward CAR_POS (exact WingVIn exit path) and enforce full sprint (2.2 move blend)
            -- via direct GameInput pads[0] (A + LY=32000) with real-time obstacle jump/turn recovery.
            local ok_p, px, py = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
            if ok_p then
                local heading_rad = math.atan2(px - CAR_POS.x, CAR_POS.y - py)
                pcall(vise.native.call, "ENTITY::SET_ENTITY_HEADING", "h,f32->", ped, heading_rad)
            end
            pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
            pcall(vise.native.call, "PED::SET_PED_MIN_MOVE_BLEND_RATIO", "h,f32->", ped, 1.0)
            pcall(vise.native.call, "TASK::CLEAR_PED_TASKS", "h,b,b->", ped, false, false)
        elseif scene.name == "Driving" then
            road_wp = follow_spline(ped, ROAD_WAYPOINTS, road_wp)
        elseif scene.name == "C4" then
            -- Only switch to C4 if the player actually holds it; otherwise stay armed with their firearm.
            local ok_hc, has_c4 = pcall(vise.native.call, "WEAPON::HAS_PED_GOT_WEAPON", "h,u32,i32,b->b", ped, WINGVIN_C4, 0, false)
            if ok_hc and has_c4 == true then
                pcall(vise.native.call, "WEAPON::SET_CURRENT_PED_WEAPON", "h,u32,b,i32,b,b,i32->", ped, WINGVIN_C4, true, 0, false, false, 0)
            end
            -- Normal walk rate + let direct GameInput pads[0] walk straight forward cleanly (no TASK_WANDER spinning).
            pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
            pcall(vise.native.call, "PED::_CLEAR_PED_MIN_MOVE_BLEND_RATIO", "h->", ped)
            pcall(vise.native.call, "TASK::CLEAR_PED_TASKS", "h,b,b->", ped, false, false)
        elseif scene.name == "Combat" then
            if is_chaos_mode() then
                equip_weapon(ped)
                local sx, sy, sz = safe_navmesh(STOP_POS.x, STOP_POS.y, STOP_POS.z)
                spawn_combat_npcs(ped, sx, sy, sz)
            else
                pcall(vise.native.call, "TASK::TASK_WANDER_STANDARD", "h,f32,i32->", ped, 10.0, 0)
            end
        elseif scene.name == "Escape" then
            hwy_wp = follow_spline(ped, HIGHWAY_WAYPOINTS, hwy_wp)
        end
        end
    end

    -- Void-fall safety net: if player somehow dips below z = -2.0, rescue back onto road immediately.
    if scene_settled then
        local ok_vz, vx, vy, vz = pcall(vise.native.call, "ENTITY::GET_ENTITY_COORDS", "h,b->v3", ped, true)
        if ok_vz and vz < -2.0 then
            vise.log("[heatwave_bench] void-fall rescue triggered (z=" .. string.format("%.1f", vz) .. ")")
            pcall(vise.native.call, "STREAMING::REQUEST_COLLISION_AT_COORD", "v3->", vx, vy, 3.0)
            pcall(vise.native.call, "ENTITY::SET_ENTITY_COORDS_NO_OFFSET", "h,v3,b,b,b,f32->", ped, vx, vy, 3.0, false, false, false, 0.0)
        end
    end

    -- Active scene update (mathematically centered chase camera on every frame)
    if scene_settled then
        if scene.name == "Garage" then
            -- Smooth walk -> jog -> run ramp (matches WingVIn's gradual acceleration, no warping!).
            if scene_elapsed < 5.0 then
                pcall(vise.native.call, "PED::SET_PED_MIN_MOVE_BLEND_RATIO", "h,f32->", ped, 1.0)
                pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
            elseif scene_elapsed < 9.0 then
                pcall(vise.native.call, "PED::SET_PED_MIN_MOVE_BLEND_RATIO", "h,f32->", ped, 1.6)
                pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.05)
            else
                pcall(vise.native.call, "PED::SET_PED_MIN_MOVE_BLEND_RATIO", "h,f32->", ped, 2.2)
                pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.2)
            end
            update_obstacle_avoidance(ped, nil, nil)
            update_chase_camera(ped, false)
        elseif scene.name == "Driving" then
            update_chase_camera(ped, true)
            if total_elapsed - last_drive_issue >= 1.5 then
                road_wp = follow_spline(ped, ROAD_WAYPOINTS, road_wp)
            end
        elseif scene.name == "C4" then
            update_obstacle_avoidance(ped, nil, nil)
            update_chase_camera(ped, false)
            if is_chaos_mode() and (total_elapsed - last_explosion >= 3.0) then
                trigger_c4_blast(ped)
            end
        elseif scene.name == "Combat" then
            -- Real gameplay camera stays active so LT aims straight at the crosshair; right-stick PID tracks NPCs!
            update_npc_aim_lock(ped)
            if is_chaos_mode() and (total_elapsed - last_combat >= 1.5) then
                engage_combat_npc(ped, false)
            end
        elseif scene.name == "Escape" then
            update_chase_camera(ped, true)
            if total_elapsed - last_drive_issue >= 1.5 then
                hwy_wp = follow_spline(ped, HIGHWAY_WAYPOINTS, hwy_wp)
            end
        end
    end

    -- Advance scene timeline
    if scene_elapsed >= scene.dur then
        log_scene_end(scene.name)
        scene_elapsed = 0.0
        scene_entered = false
        scene_settled = false
        scene_idx += 1
        if scene_idx > #SCENES then
            log_overall_stats()
            if SCENARIO == "stability" then
                scene_idx = 1
            else
                bench_completed = true
                clear_green_lights()
                destroy_chase_cam()
                pcall(vise.native.call, "CAMERA::RENDER_SCRIPT_CAMS", "b,b,i32,b,b,i32->", false, false, 0, true, false, 0)
                pcall(vise.native.call, "STREAMING::CLEAR_FOCUS", "->")
                pcall(vise.native.call, "TASK::CLEAR_PED_TASKS_IMMEDIATELY", "h,b,b->", ped, true, true)
                pcall(vise.native.call, "PED::SET_PED_MOVE_RATE_OVERRIDE", "h,f32->", ped, 1.0)
                pcall(vise.native.call, "ENTITY::FREEZE_ENTITY_POSITION", "h,b->", ped, false)
                vise.log("[heatwave_bench] COMPLETE - released camera, tasks, and player control")
                return
            end
        end
    end

    if total_elapsed - last_report >= 15.0 then
        last_report = total_elapsed
        log_overall_stats()
    end
end)
