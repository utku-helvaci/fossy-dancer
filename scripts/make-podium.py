"""Builds Fossy Dancer's built-in podium in Blender and saves it as a binary glTF file.

    blender --background --factory-startup --python scripts/make-podium.py -- resources/podium.glb

The podium is a round stage with two tiers, lathed from a profile: a dark body, brushed-metal
step and rim, and light strips (the "LED" material) that Fossy Dancer lights in the colors of
the chords it hears. It is 1.4 m wide and 0.25 m tall, for a dancer about 1.6 m tall; the app
scales it to the dancer anyway. Its top, the dance floor, is flat.
"""

import math
import sys

import bpy

SEGMENTS = 96
MATERIALS = ["Body", "Trim", "Floor", "LED"]


def arc(center_r, center_z, radius, start, end, steps):
    """Points on a quarter circle, for rounded edges."""
    points = []
    for step in range(steps + 1):
        angle = math.radians(start + (end - start) * step / steps)
        points.append((center_r + radius * math.cos(angle), center_z + radius * math.sin(angle)))
    return points


def profile():
    """The silhouette from the bottom center outwards, up the sides and in over the top, as
    (radius, height, material of the segment that ends at the point)."""
    points = []

    def add(new_points, material):
        for r, z in new_points:
            if points and abs(points[-1][0] - r) < 1e-6 and abs(points[-1][1] - z) < 1e-6:
                continue
            points.append((r, z, material))

    add([(0.0, 0.0), (0.64, 0.0)], "Body")  # the bottom, on a recessed plinth
    add([(0.64, 0.014)], "Body")
    add(arc(0.685, 0.029, 0.015, -90, 0, 3), "Body")  # lower tier, bottom edge
    add([(0.70, 0.058), (0.692, 0.062)], "Body")  # into a groove
    add([(0.692, 0.078)], "LED")  # light strip
    add([(0.70, 0.082)], "Body")
    add(arc(0.685, 0.12, 0.015, 0, 90, 3), "Body")  # lower tier, top edge
    add([(0.575, 0.135)], "Trim")  # the step
    add([(0.56, 0.135), (0.56, 0.174), (0.552, 0.178)], "Body")
    add([(0.552, 0.192)], "LED")  # upper tier light strip
    add([(0.56, 0.196)], "Body")
    add(arc(0.545, 0.235, 0.015, 0, 90, 3), "Body")  # upper tier, top edge
    add([(0.505, 0.25)], "Trim")  # the rim
    add([(0.495, 0.25)], "LED")  # a light ring set into the floor
    add([(0.0, 0.25)], "Floor")  # the dance floor
    return points


def material(name, base, metallic, roughness, emission=None):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = next(node for node in mat.node_tree.nodes if node.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = (*base, 1.0)
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    if emission:
        bsdf.inputs["Emission Color"].default_value = (*emission, 1.0)
        bsdf.inputs["Emission Strength"].default_value = 1.0
    return mat


def build():
    """Adds the podium to the current scene and returns it."""
    points = profile()
    verts, faces, face_materials, rings = [], [], [], []
    for r, z, _ in points:
        if r < 1e-9:
            rings.append([len(verts)])
            verts.append((0.0, 0.0, z))
            continue
        ring = []
        for index in range(SEGMENTS):
            angle = 2 * math.pi * index / SEGMENTS
            ring.append(len(verts))
            verts.append((r * math.cos(angle), r * math.sin(angle), z))
        rings.append(ring)

    for j in range(1, len(points)):
        below, above = rings[j - 1], rings[j]
        material_index = MATERIALS.index(points[j][2])
        for i in range(SEGMENTS):
            n = (i + 1) % SEGMENTS
            if len(below) == 1:
                faces.append((below[0], above[n], above[i]))
            elif len(above) == 1:
                faces.append((below[i], below[n], above[0]))
            else:
                faces.append((below[i], below[n], above[n], above[i]))
            face_materials.append(material_index)

    mesh = bpy.data.meshes.new("Podium")
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    mesh.polygons.foreach_set("material_index", face_materials)
    mesh.polygons.foreach_set("use_smooth", [True] * len(faces))
    # Smooth around, creased where the profile turns sharply.
    mesh.set_sharp_from_angle(angle=math.radians(35))

    materials = {
        "Body": material("Body", (0.075, 0.078, 0.095), 0.25, 0.32),
        "Trim": material("Trim", (0.62, 0.63, 0.66), 1.0, 0.28),
        "Floor": material("Floor", (0.15, 0.152, 0.17), 0.0, 0.22),
        "LED": material("LED", (1.0, 1.0, 1.0), 0.0, 0.5, emission=(1.0, 1.0, 1.0)),
    }
    for name in MATERIALS:
        mesh.materials.append(materials[name])

    podium = bpy.data.objects.new("Podium", mesh)
    bpy.context.scene.collection.objects.link(podium)
    return podium


def export(podium, path):
    for obj in bpy.context.scene.objects:
        obj.select_set(obj == podium)
    bpy.context.view_layer.objects.active = podium
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        use_selection=True,
        export_apply=True,
        export_yup=True,
        export_texcoords=False,
        export_normals=True,
        export_tangents=False,
        export_materials="EXPORT",
        export_vertex_color="NONE",
        export_animations=False,
        export_skins=False,
        export_morph=False,
        export_cameras=False,
        export_lights=False,
        export_extras=False,
        export_copyright="Fossy Dancer (GPL-3.0-or-later)",
        will_save_settings=False,
    )


def main():
    arguments = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    if len(arguments) != 1:
        raise SystemExit("usage: blender --background --factory-startup --python make-podium.py -- out.glb")
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)
    export(build(), arguments[0])


if __name__ == "__main__":
    main()
