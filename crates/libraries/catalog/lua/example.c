#include <lauxlib.h>
#include <lua.h>
#include <lualib.h>
#include <stdio.h>

// A function in C that scripts can call.
static int damage(lua_State *lua) {
    double strength = luaL_checknumber(lua, 1), armor = luaL_checknumber(lua, 2);
    lua_pushnumber(lua, strength * 10 / (10 + armor));
    return 1;
}

static const char script[] =
    "local enemies = {{name = 'Slime', armor = 0}, {name = 'Knight', armor = 15}}\n"
    "function attack(strength)\n"
    "    local total = 0\n"
    "    for _, enemy in ipairs(enemies) do\n"
    "        local loses = damage(strength, enemy.armor)\n"
    "        print(enemy.name .. ' loses ' .. loses)\n"
    "        total = total + loses\n"
    "    end\n"
    "    return total\n"
    "end\n";

int main(void) {
    lua_State *lua = luaL_newstate();
    luaL_openlibs(lua);
    lua_register(lua, "damage", damage);

    if (luaL_dostring(lua, script) != LUA_OK) {
        printf("%s\n", lua_tostring(lua, -1));
        return 1;
    }
    // Calls the function of the script.
    lua_getglobal(lua, "attack");
    lua_pushnumber(lua, 25);
    if (lua_pcall(lua, 1, 1, 0) != LUA_OK) {
        printf("%s\n", lua_tostring(lua, -1));
        return 1;
    }
    printf("Together: %g\n", lua_tonumber(lua, -1));
    lua_close(lua);
    return 0;
}
