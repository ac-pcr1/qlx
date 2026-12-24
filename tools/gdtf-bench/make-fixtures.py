"""Rebuild fixtures/synth_*.gdtf and fixtures/bad_*.gdtf from fixtures/Generic@RGBW8@test.gdtf.
Run: python3 -I make-fixtures.py"""
import io, os, zipfile

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures")
src = open(os.path.join(HERE, "Generic@RGBW8@test.gdtf"), "rb").read()
x = zipfile.ZipFile(io.BytesIO(src)).read("description.xml").decode()


def mk(name, xml):
    with zipfile.ZipFile(os.path.join(HERE, name), "w", zipfile.ZIP_DEFLATED) as o:
        o.writestr("description.xml", xml)


def raw(name, data):
    open(os.path.join(HERE, name), "wb").write(data)


# corrupt input
raw("bad_truncated.gdtf", src[: len(src) // 2])
raw("bad_notzip.gdtf", b"hello" * 100)
raw("bad_empty.gdtf", b"")
with zipfile.ZipFile(os.path.join(HERE, "bad_zip_no_desc.gdtf"), "w") as o:
    o.writestr("other.txt", "x")
mk("bad_xml_cut.gdtf", x[: len(x) // 2])
mk("bad_no_fixturetype.gdtf", '<?xml version="1.0"?><GDTF DataVersion="1.2"></GDTF>')
mk("bad_break_zero.gdtf", x.replace('DMXBreak="1"', 'DMXBreak="0"'))
mk("bad_offset_text.gdtf", x.replace('Offset="1"', 'Offset="abc"', 1))

# synthetic structure
P = "{1,0,0,0}{0,1,0,0}{0,0,1,0}{0,0,0,1}"
g0, g1 = x.index("<Geometries>"), x.index("</Geometries>") + len("</Geometries>")
c0, c1 = x.index("<DMXModes>"), x.index("</DMXModes>") + len("</DMXModes>")


def chan(attr, off, geom="Cell", brk="1"):
    return (f'<DMXChannel DMXBreak="{brk}" Geometry="{geom}" Highlight="255/1" InitialFunction="{geom}_{attr}.{attr}.{attr} 1" Offset="{off}">'
            f'<LogicalChannel Attribute="{attr}" Master="None" MibFade="0" Snap="No">'
            f'<ChannelFunction Attribute="{attr}" DMXFrom="0/1" Default="0/1" Name="{attr} 1" PhysicalFrom="0" PhysicalTo="1"/>'
            f'</LogicalChannel></DMXChannel>')


def modes(chs):
    return f'<DMXModes><DMXMode Geometry="Body" Name="Default"><DMXChannels>{chs}</DMXChannels><Relations/><FTMacros/></DMXMode></DMXModes>'


refs = "".join(
    f'<GeometryReference Geometry="Cell" Model="Beam" Name="Cell {i + 1}" Position="{P}"><Break DMXBreak="1" DMXOffset="{1 + 3 * i}"/></GeometryReference>'
    for i in range(4))
geo = f'<Geometries><Geometry Model="Body" Name="Body" Position="{P}"><Geometry Model="Beam" Name="Cell" Position="{P}"/>{refs}</Geometry></Geometries>'
rgb = chan("ColorAdd_R", 1) + chan("ColorAdd_G", 2) + chan("ColorAdd_B", 3)
mk("synth_4cell_rgb.gdtf", x[:g0] + geo + x[g1:c0] + modes(rgb) + x[c1:])
b = lambda a, o, br="1": chan(a, o, "Beam", br)
mk("synth_second_break.gdtf", x[:c0] + modes(b("ColorAdd_R", 1) + b("ColorAdd_G", 2) + b("ColorAdd_B", 3) + b("Dimmer", 1, "2")) + x[c1:])
