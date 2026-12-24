--!strict
local Postretro = require("postretro")

local M = {}

M.wire = Postretro.defineStore("wire", {
  beforeWait = { type = "number", default = 0 },
  afterWait = { type = "number", default = 0 },
  crossed = { type = "number", default = 0 },
})

return M
