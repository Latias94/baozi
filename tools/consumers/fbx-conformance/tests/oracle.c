#include <float.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "ufbx.h"

typedef struct {
    size_t draws;
    size_t faces;
    size_t skinned_draws;
    double minimum[3];
    double maximum[3];
} world_bounds;

static ufbx_vec3 world_position(const ufbx_node *node, size_t corner)
{
    const ufbx_mesh *mesh = node->mesh;
    ufbx_vec3 position = ufbx_get_vertex_vec3(&mesh->skinned_position, corner);
    if (mesh->skinned_is_local) {
        position = ufbx_transform_position(&node->geometry_to_world, position);
    }
    return position;
}

static world_bounds measure(const ufbx_scene *scene)
{
    world_bounds bounds = { 0, 0, 0, { DBL_MAX, DBL_MAX, DBL_MAX }, { -DBL_MAX, -DBL_MAX, -DBL_MAX } };
    for (size_t i = 0; i < scene->nodes.count; i++) {
        const ufbx_node *node = scene->nodes.data[i];
        const ufbx_mesh *mesh = node->mesh;
        if (!mesh) continue;
        bounds.draws++;
        bounds.faces += mesh->num_faces;
        bounds.skinned_draws += mesh->skin_deformers.count != 0;
        for (size_t j = 0; j < mesh->num_indices; j++) {
            ufbx_vec3 position = world_position(node, j);
            for (size_t axis = 0; axis < 3; axis++) {
                if (position.v[axis] < bounds.minimum[axis]) bounds.minimum[axis] = position.v[axis];
                if (position.v[axis] > bounds.maximum[axis]) bounds.maximum[axis] = position.v[axis];
            }
        }
    }
    return bounds;
}

static void print_bounds(world_bounds bounds)
{
    printf("[%.17g, %.17g, %.17g, %.17g, %.17g, %.17g]",
        bounds.minimum[0], bounds.minimum[1], bounds.minimum[2],
        bounds.maximum[0], bounds.maximum[1], bounds.maximum[2]);
}

static void print_polygons(const ufbx_scene *scene, const char *indent)
{
    fputc('[', stdout);
    const char *separator = "";
    for (size_t node_index = 0; node_index < scene->nodes.count; node_index++) {
        const ufbx_node *node = scene->nodes.data[node_index];
        if (!node->mesh) continue;
        for (size_t face_index = 0; face_index < node->mesh->faces.count; face_index++) {
            const ufbx_face face = node->mesh->faces.data[face_index];
            printf("%s\n%s  [", separator, indent);
            for (size_t corner = 0; corner < face.num_indices; corner++) {
                const ufbx_vec3 position = world_position(node, face.index_begin + corner);
                printf("%s[%.17g, %.17g, %.17g]", corner ? ", " : "",
                    position.x, position.y, position.z);
            }
            fputc(']', stdout);
            separator = ",";
        }
    }
    if (*separator) printf("\n%s", indent);
    fputc(']', stdout);
}

static void print_error(const ufbx_error *error)
{
    char message[1024];
    ufbx_format_error(message, sizeof(message), error);
    fputs(message, stderr);
}

static void print_string(ufbx_string value)
{
    fputc('"', stdout);
    for (size_t i = 0; i < value.length; i++) {
        unsigned char c = (unsigned char)value.data[i];
        if (c == '"' || c == '\\') printf("\\%c", c);
        else if (c < 32) printf("\\u%04x", (unsigned)c);
        else fputc(c, stdout);
    }
    fputc('"', stdout);
}

static const char *material_shader(ufbx_shader_type type)
{
    switch (type) {
    case UFBX_SHADER_3DS_MAX_PHYSICAL_MATERIAL: return "max_physical";
    case UFBX_SHADER_3DS_MAX_PBR_METAL_ROUGH: return "max_metal_rough";
    case UFBX_SHADER_3DS_MAX_PBR_SPEC_GLOSS: return "max_spec_gloss";
    case UFBX_SHADER_GLTF_MATERIAL: return "max_gltf";
    case UFBX_SHADER_OPENPBR_MATERIAL: return "openpbr";
    case UFBX_SHADER_ARNOLD_STANDARD_SURFACE: return "arnold";
    case UFBX_SHADER_OSL_STANDARD_SURFACE: return "osl";
    case UFBX_SHADER_SHADERFX_GRAPH: return "stingray";
    default: return "other";
    }
}

static void print_materials(const ufbx_scene *scene)
{
    static const struct {
        const char *name;
        ufbx_material_pbr_map index;
    } properties[] = {
        { "base_color", UFBX_MATERIAL_PBR_BASE_COLOR },
        { "base_factor", UFBX_MATERIAL_PBR_BASE_FACTOR },
        { "metalness", UFBX_MATERIAL_PBR_METALNESS },
        { "roughness", UFBX_MATERIAL_PBR_ROUGHNESS },
        { "glossiness", UFBX_MATERIAL_PBR_GLOSSINESS },
        { "normal", UFBX_MATERIAL_PBR_NORMAL_MAP },
        { "opacity", UFBX_MATERIAL_PBR_OPACITY },
        { "specular_factor", UFBX_MATERIAL_PBR_SPECULAR_FACTOR },
        { "specular_color", UFBX_MATERIAL_PBR_SPECULAR_COLOR },
        { "ior", UFBX_MATERIAL_PBR_SPECULAR_IOR },
        { "anisotropy", UFBX_MATERIAL_PBR_SPECULAR_ANISOTROPY },
        { "rotation", UFBX_MATERIAL_PBR_SPECULAR_ROTATION },
        { "transmission", UFBX_MATERIAL_PBR_TRANSMISSION_FACTOR },
        { "transmission_color", UFBX_MATERIAL_PBR_TRANSMISSION_COLOR },
        { "transmission_depth", UFBX_MATERIAL_PBR_TRANSMISSION_DEPTH },
        { "coat_factor", UFBX_MATERIAL_PBR_COAT_FACTOR },
        { "coat_roughness", UFBX_MATERIAL_PBR_COAT_ROUGHNESS },
        { "coat_normal", UFBX_MATERIAL_PBR_COAT_NORMAL },
        { "emission_factor", UFBX_MATERIAL_PBR_EMISSION_FACTOR },
        { "emission_color", UFBX_MATERIAL_PBR_EMISSION_COLOR },
        { "sheen_factor", UFBX_MATERIAL_PBR_SHEEN_FACTOR },
        { "sheen_color", UFBX_MATERIAL_PBR_SHEEN_COLOR },
        { "sheen_roughness", UFBX_MATERIAL_PBR_SHEEN_ROUGHNESS },
        { "film_factor", UFBX_MATERIAL_PBR_THIN_FILM_FACTOR },
        { "film_thickness", UFBX_MATERIAL_PBR_THIN_FILM_THICKNESS },
        { "film_ior", UFBX_MATERIAL_PBR_THIN_FILM_IOR },
    };
    fputs("[", stdout);
    for (size_t i = 0; i < scene->materials.count; i++) {
        const ufbx_material *material = scene->materials.data[i];
        printf("%s\n  {\"name\": ", i ? "," : "");
        print_string(material->name);
        printf(", \"shader\": \"%s\", \"maps\": {", material_shader(material->shader_type));
        const char *separator = "";
        for (size_t j = 0; j < sizeof(properties) / sizeof(properties[0]); j++) {
            const ufbx_material_map *map = &material->pbr.maps[properties[j].index];
            const ufbx_vec4 v = map->value_vec4;
            if (!map->has_value && !map->texture && !v.x && !v.y && !v.z && !v.w) continue;
            printf("%s\n    \"%s\": {\"value\": [%.17g, %.17g, %.17g, %.17g], \"texture\": ",
                separator, properties[j].name, v.x, v.y, v.z, v.w);
            if (map->texture) print_string(map->texture->name);
            else fputs("null", stdout);
            printf(", \"enabled\": %s}", map->texture_enabled ? "true" : "false");
            separator = ",";
        }
        fputs("\n  }}", stdout);
    }
    puts("\n]");
}

int main(int argc, char **argv)
{
    const bool vertices = argc > 1 && strcmp(argv[1], "--vertices") == 0;
    const bool materials = argc > 1 && strcmp(argv[1], "--materials") == 0;
    const int file_arg = vertices || materials ? 2 : 1;
    if (argc <= file_arg || (materials && argc != file_arg + 1)) {
        fputs("Usage: ufbx-oracle [--vertices] FILE [CLIP_FRACTION ...]\n"
            "       ufbx-oracle --materials FILE\n", stderr);
        return 2;
    }
    ufbx_load_opts load = { 0 };
    load.evaluate_skinning = true;
    ufbx_error error;
    ufbx_scene *authored = ufbx_load_file(argv[file_arg], &load, &error);
    if (!authored) {
        print_error(&error);
        return 1;
    }
    if (materials) {
        print_materials(authored);
        ufbx_free_scene(authored);
        return 0;
    }

    world_bounds rest = measure(authored);
    printf("{\n  \"draws\": %zu,\n  \"faces\": %zu,\n  \"unit_meters\": %.17g,\n  \"rest\": ",
        rest.draws, rest.faces, authored->settings.unit_meters);
    print_bounds(rest);
    if (vertices) {
        printf(",\n  \"skinned_draws\": %zu,\n  \"rest_polygons\": ", rest.skinned_draws);
        print_polygons(authored, "  ");
    }
    if (argc == file_arg + 1) {
        puts(",\n  \"frames\": []\n}");
        ufbx_free_scene(authored);
        return 0;
    }
    if (authored->anim_stacks.count == 0) {
        fputs("No animation stack for requested samples\n", stderr);
        ufbx_free_scene(authored);
        return 1;
    }

    const ufbx_anim_stack *stack = authored->anim_stacks.data[0];
    const double duration = stack->time_end - stack->time_begin;
    printf(",\n  \"duration_seconds\": %.17g,\n  \"frames\": [\n", duration);
    for (int arg = file_arg + 1; arg < argc; arg++) {
        char *end;
        const double fraction = strtod(argv[arg], &end);
        if (end == argv[arg] || *end || !isfinite(fraction) || fraction < 0.0 || fraction > 1.0) {
            fputs("Expected a clip fraction in [0, 1]\n", stderr);
            ufbx_free_scene(authored);
            return 2;
        }
        const double time = stack->time_begin + fraction * duration;
        ufbx_evaluate_opts opts = { 0 };
        opts.evaluate_skinning = true;
        ufbx_scene *scene = ufbx_evaluate_scene(authored, stack->anim, time, &opts, &error);
        if (!scene) {
            print_error(&error);
            ufbx_free_scene(authored);
            return 1;
        }
        printf("    {\"fraction\": %.17g, \"bounds\": ", fraction);
        print_bounds(measure(scene));
        if (vertices) {
            fputs(", \"polygons\": ", stdout);
            print_polygons(scene, "    ");
        }
        printf("}%s\n", arg + 1 == argc ? "" : ",");
        ufbx_free_scene(scene);
    }
    puts("  ]\n}");
    ufbx_free_scene(authored);
    return 0;
}
