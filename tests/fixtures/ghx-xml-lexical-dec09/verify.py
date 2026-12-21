"""Independent fixture expectations (stdlib XML parser, no NODES code)."""
from pathlib import Path
import xml.etree.ElementTree as ET

path = Path(__file__).with_name("ordered-text.ghx")
root = ET.fromstring(path.read_bytes())
collection = root.find("./chunks/chunk[@name='Definition']/chunks/chunk[@name='DefinitionObjects']")
objects = collection.findall("./chunks/chunk[@name='Object']")
assert [int(o.attrib["index"]) for o in objects] == [2, 1, 0]
containers = {
    int(o.attrib["index"]): o.find("./chunks/chunk[@name='Container']")
    for o in objects
}

def item(chunk, name):
    return chunk.find(f"./items/item[@name='{name}']").text

add = containers[2]
assert item(add, "NickName") == "  前 & <座標>🚀  "
assert item(add, "Description") == "  行\n二 \"quoted\" 'single'  "
assert item(containers[1], "NickName") == "   "
data = add.find("./chunks/chunk[@name='ParameterData']")
ports = data.findall("./chunks/chunk[@name='InputParam']")
assert [int(p.attrib["index"]) for p in ports] == [1, 0]
b, a = ports
assert item(b, "NickName") == "  入力B  "
raw_sources = b.findall("./items/item[@name='Source']")
assert [int(s.attrib["index"]) for s in raw_sources] == [1, 0]
ordered = sorted(raw_sources, key=lambda s: int(s.attrib["index"]))
ids = [item(containers[i], "InstanceGuid") for i in (0, 1)]
assert [s.text.lower() for s in ordered] == [ids[1], ids[0]]
assert item(a, "Source").lower() == ids[0]
fallback = float(a.find("./chunks/chunk[@name='PersistentData']/chunks/chunk/chunks/chunk/items/item[@name='number']").text)
values = [
    float(item(containers[i].find("./chunks/chunk[@name='Slider']"), "Value"))
    for i in (0, 1)
]
assert values == [3.25, 7.5]
assert fallback == -1.25
assert [values[0] + v for v in reversed(values)] == [10.75, 6.5]
assert [fallback + v for v in reversed(values)] == [6.25, 2.0]
print("GHX fixture XML and independent arithmetic oracle: OK")
