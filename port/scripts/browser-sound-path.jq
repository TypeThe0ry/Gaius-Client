def browser_sound_root: "minecraft/sounds/";

def browser_sound_group: split("/")[2];

# Ordered groups supported by the portable asset pack. The fetch and shell build
# also accept other playable groups for new versions.
def browser_sound_groups:
  ["block", "random", "dig", "step", "mob", "entity", "item", "damage", "liquid",
   "fire", "portal", "minecart", "enchant", "fireworks", "event", "note", "tile",
   "ambient", "ui"];

def browser_sound_path:
  startswith(browser_sound_root)
  and endswith(".ogg")
  and (browser_sound_group as $group | ($group | IN("music", "records")) | not);

# Explicitly require the toast cues and the numbered stonecutter cut variants.
# Other UI sounds are still covered by the group rule.
def browser_required_ui_sound:
  test("^" + browser_sound_root + "ui/(toast/(in|out|challenge_complete)|stonecutter/cut[0-9]+)[.]ogg$");

def browser_ui_sound_order:
  split("/")[-1]
  | if . == "in.ogg" then 0
    elif . == "out.ogg" then 1
    elif . == "challenge_complete.ogg" then 2
    else 2 + (capture("cut(?<number>[0-9]+)").number | tonumber)
    end;
