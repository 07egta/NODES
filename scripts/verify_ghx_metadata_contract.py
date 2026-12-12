#!/usr/bin/env python3
"""Independent GHX metadata fixture oracle (Python standard library only)."""
from pathlib import Path
import xml.etree.ElementTree as ET

FILE = Path(__file__).resolve().parents[1] / "tests/fixtures/ghx-metadata-contract/document-and-sliders.ghx"


def item(node, name):
    matches = node.findall("./items/item[@name='%s']" % name)
    assert len(matches) == 1, (name, len(matches))
    return matches[0].text


def chunk(node, name):
    matches = node.findall("./chunks/chunk[@name='%s']" % name)
    assert len(matches) == 1, (name, len(matches))
    return matches[0]


def verify():
    root = ET.parse(FILE).getroot()
    assert root.tag == "Archive" and root.get("name") == "Root"
    definition = chunk(root, "Definition")
    props = chunk(definition, "DefinitionProperties")
    assert item(props, "Name") == "Metadata roundtrip source"
    assert item(props, "Description") == "Independent GHX metadata fixture - 日本語 & entities"
    assert item(props, "DocumentID") == "a1a1a1a1-b2b2-4c4c-8d8d-eeeeeeeeeeee"
    collection = chunk(definition, "DefinitionObjects")
    objects = collection.findall("./chunks/chunk[@name='Object']")
    assert item(collection, "ObjectCount") == str(len(objects)) == "2"
    expected = [
        ("11111111-2222-4333-8444-555555555555", "半径 & height",
         "User slider description & 文書", "-125.5", "89.25", "7.5"),
        ("66666666-7777-4888-8999-aaaaaaaaaaaa", "Second slider",
         "Separate description", "250.125", "-310.5", "2"),
    ]
    for index, (obj, (guid, nickname, desc, x, y, value)) in enumerate(zip(objects, expected)):
        assert obj.get("index") == str(index)
        assert item(obj, "GUID") == "57da07bd-ecab-415d-9d86-af36d7073abc"
        assert item(obj, "Name") == "Number Slider"
        container = chunk(obj, "Container")
        assert item(container, "InstanceGuid") == guid
        assert item(container, "NickName") == nickname
        assert item(container, "Description") == desc
        pivot = chunk(container, "Attributes").find("./items/item[@name='Pivot']")
        assert pivot is not None
        assert pivot.findtext("X") == x
        assert pivot.findtext("Y") == y
        assert item(chunk(container, "Slider"), "Value") == value
    print("PASS: independent GHX fixture metadata oracle (2 supported sliders)")


if __name__ == "__main__":
    verify()
