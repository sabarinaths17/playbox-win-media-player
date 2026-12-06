local Element = require('elements/Element')
local Button = require('elements/Button')

-- PlayBox: Netflix-style chrome.
--  * dark gradients behind the top and bottom UI
--  * back arrow (top-left) that closes the player and returns to PlayBox
--  * centered title in the controls row
-- Everything fades in/out together with the rest of uosc.
---@class Backdrop : Element
local Backdrop = class(Element)

function Backdrop:new() return Class.new(self) --[[@as Backdrop]] end

local function vis(id)
	local e = Elements[id]
	if e and e.enabled ~= false and e.get_visibility then return e:get_visibility() end
	return 0
end
local function ui_visibility()
	return math.max(vis('timeline'), vis('controls'), vis('top_bar'))
end

function Backdrop:init()
	Element.init(self, 'backdrop', {render_order = 0.1, ignores_curtain = true})
	self.back = Button:new('back_button', {
		icon = 'arrow_back', tooltip = 'Back', render_order = 7,
		on_click = function() mp.command('quit') end,
	})
	self.back.get_visibility = function() return ui_visibility() end
end

local function gradient(ass, x0, x1, y0, y1, max_opacity, visibility, flip)
	local n = 28
	local h = (y1 - y0) / n
	for i = 0, n - 1 do
		local t = (i + 1) / n
		if flip then t = 1 - i / n end
		local ya, yb = math.floor(y0 + i * h), math.floor(y0 + (i + 1) * h)
		if yb > ya then
			ass:rect(x0, ya, x1, yb, {color = '000000', opacity = max_opacity * t * t * visibility})
		end
	end
end

function Backdrop:render()
	local W, H, scale = display.width, display.height, state.scale
	local ass = assdraw.ass_new()
	local ui = ui_visibility()
	local bottom = math.max(vis('timeline'), vis('controls'), ui * 0.0)
	if ui > 0 then bottom = ui end

	if bottom > 0 then
		local tl = Elements.timeline
		local top = (tl and tl.enabled and tl.ay or H - 160 * scale) - 60 * scale
		if top < 0 then top = 0 end
		gradient(ass, 0, W, top, H, 0.88, bottom, false)
	end
	if ui > 0 then
		gradient(ass, 0, W, 0, math.min(H, 90 * scale), 0.75, ui, true)
	end

	-- Back arrow (top-left)
	local size = round(options.controls_size * scale)
	local ax, ay = round(18 * scale), round(14 * scale)
	local b = self.back
	if b.ax ~= ax or b.ay ~= ay or b.bx ~= ax + size then
		b.ax, b.ay, b.bx, b.by = ax, ay, ax + size, ay + size
		b:on_coordinates()
	end
	b.enabled = true

	-- Title, centered in the controls row
	local c = Elements.controls
	if ui > 0 and c and c.enabled then
		local raw = mp.get_property('media-title') or ''
		if raw ~= '' then
			local fs = math.floor(size * 0.46 * options.font_scale)
			local side = (size + round(options.controls_spacing * scale)) * 6.8
			local avail = W - 2 * side
			if avail > 140 * scale then
				local opts = {size = fs, bold = true, color = 'ffffff', border = 1.2, border_color = '000000', opacity = ui}
				local text = raw
				while #text > 4 and text_width(text, opts) > avail do
					text = text:sub(1, #text - 2)
					if text_width(text .. '…', opts) <= avail then text = text .. '…'; break end
				end
				ass:txt(W / 2, (c.ay + c.by) / 2, 5, ass_escape(text), opts)
			end
		end
	end
	return ass
end

return Backdrop
