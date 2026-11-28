#include <assimp/Importer.hpp>
#include <assimp/config.h>
#include <assimp/scene.h>
#include <assimp/version.h>

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <iomanip>
#include <iostream>
#include <limits>
#include <stdexcept>
#include <tuple>
#include <unordered_map>
#include <vector>

using WorldTransforms = std::unordered_map<const aiNode *, aiMatrix4x4>;

static aiVector3D mix(aiVector3D from, aiVector3D to, ai_real fraction)
{
    return from + fraction * (to - from);
}

static aiQuaternion mix(aiQuaternion from, aiQuaternion to, ai_real fraction)
{
    aiQuaternion value;
    aiQuaternion::Interpolate(value, from, to, fraction);
    return value.Normalize();
}

template <typename Key>
static auto sample(const Key *keys, unsigned count, double tick)
{
    if (count == 0) throw std::runtime_error("Animation has an empty key stream");
    const auto *after = std::upper_bound(keys, keys + count, tick,
        [](double value, const Key &key) { return value < key.mTime; });
    if (after == keys) return keys->mValue;
    if (after == keys + count) return (after - 1)->mValue;
    const auto &before = *(after - 1);
    const auto fraction = static_cast<ai_real>((tick - before.mTime) / (after->mTime - before.mTime));
    return mix(before.mValue, after->mValue, fraction);
}

static aiMatrix4x4 local_transform(const aiNode &node, const aiAnimation *clip, double tick)
{
    if (clip) {
        for (unsigned i = 0; i < clip->mNumChannels; i++) {
            const aiNodeAnim &channel = *clip->mChannels[i];
            if (channel.mNodeName != node.mName) continue;
            const auto translation = sample(channel.mPositionKeys, channel.mNumPositionKeys, tick);
            const auto rotation = sample(channel.mRotationKeys, channel.mNumRotationKeys, tick);
            const auto scale = sample(channel.mScalingKeys, channel.mNumScalingKeys, tick);
            aiMatrix4x4 translate, scaling;
            aiMatrix4x4::Translation(translation, translate);
            aiMatrix4x4::Scaling(scale, scaling);
            return translate * aiMatrix4x4(rotation.GetMatrix()) * scaling;
        }
    }
    return node.mTransformation;
}

static void compose_worlds(const aiNode &node, const aiMatrix4x4 &parent, const aiAnimation *clip,
    double tick, WorldTransforms &worlds)
{
    const auto world = parent * local_transform(node, clip, tick);
    worlds.emplace(&node, world);
    for (unsigned i = 0; i < node.mNumChildren; i++) {
        compose_worlds(*node.mChildren[i], world, clip, tick, worlds);
    }
}

static std::vector<aiVector3D> world_points(const aiScene &scene, const aiAnimation *clip, double tick)
{
    WorldTransforms worlds;
    compose_worlds(*scene.mRootNode, aiMatrix4x4{}, clip, tick, worlds);
    std::vector<aiVector3D> points;
    for (const auto &[node, world] : worlds) {
        for (unsigned i = 0; i < node->mNumMeshes; i++) {
            const aiMesh &mesh = *scene.mMeshes[node->mMeshes[i]];
            std::vector<aiVector3D> positions(mesh.mNumVertices);
            std::vector<ai_real> totals(mesh.mNumVertices, 0);
            for (unsigned j = 0; j < mesh.mNumBones; j++) {
                const aiBone &bone = *mesh.mBones[j];
                const auto *joint = scene.mRootNode->FindNode(bone.mName);
                const auto palette = worlds.at(joint) * bone.mOffsetMatrix;
                for (unsigned k = 0; k < bone.mNumWeights; k++) {
                    const auto [vertex, weight] = bone.mWeights[k];
                    positions.at(vertex) += weight * (palette * mesh.mVertices[vertex]);
                    totals.at(vertex) += weight;
                }
            }
            for (unsigned vertex = 0; vertex < mesh.mNumVertices; vertex++) {
                aiVector3D point = totals[vertex] > 0
                    ? positions[vertex] / totals[vertex]
                    : world * mesh.mVertices[vertex];
                if (!std::isfinite(point.x) || !std::isfinite(point.y) || !std::isfinite(point.z)) {
                    throw std::runtime_error("Non-finite world point");
                }
                if (point.x == 0) point.x = 0;
                if (point.y == 0) point.y = 0;
                if (point.z == 0) point.z = 0;
                points.push_back(point);
            }
        }
    }
    std::sort(points.begin(), points.end(), [](const aiVector3D &a, const aiVector3D &b) {
        return std::tie(a.x, a.y, a.z) < std::tie(b.x, b.y, b.z);
    });
    points.erase(std::unique(points.begin(), points.end()), points.end());
    return points;
}

static unsigned placement_count(const aiNode &node)
{
    unsigned count = node.mNumMeshes;
    for (unsigned i = 0; i < node.mNumChildren; i++) {
        count += placement_count(*node.mChildren[i]);
    }
    return count;
}

static void print_points(const std::vector<aiVector3D> &points, const char *indent)
{
    std::cout << '[';
    for (size_t i = 0; i < points.size(); i++) {
        const auto &point = points[i];
        if (i > 0) std::cout << ',';
        std::cout << '\n' << indent << "  [" << point.x << ", " << point.y << ", " << point.z << ']';
    }
    if (!points.empty()) std::cout << '\n' << indent;
    std::cout << ']';
}

int main(int argc, char **argv)
try {
    if (argc < 2) {
        std::cerr << "Usage: assimp-collada-oracle FILE [CLIP_FRACTION ...]\n";
        return 2;
    }
    if (aiGetVersionMajor() != 6 || aiGetVersionMinor() != 0 || aiGetVersionPatch() != 6
        || aiGetVersionRevision() != 0x6bf4b3a4 || sizeof(ai_real) != 4
        || (aiGetCompileFlags() & ASSIMP_CFLAGS_DOUBLE_SUPPORT) != 0) {
        throw std::runtime_error("Use the pinned Assimp 6bf4b3a4 source and its single-precision library");
    }
    Assimp::Importer importer;
    importer.SetPropertyBool(AI_CONFIG_IMPORT_COLLADA_IGNORE_UP_DIRECTION, true);
    importer.SetPropertyBool(AI_CONFIG_IMPORT_NO_SKELETON_MESHES, true);
    const aiScene *scene = importer.ReadFile(argv[1], 0);
    if (!scene) throw std::runtime_error(importer.GetErrorString());

    unsigned faces = 0, bones = 0, max_uv_sets = 0;
    for (unsigned i = 0; i < scene->mNumMeshes; i++) {
        const aiMesh &mesh = *scene->mMeshes[i];
        faces += mesh.mNumFaces;
        bones += mesh.mNumBones;
        max_uv_sets = std::max(max_uv_sets, mesh.GetNumUVChannels());
    }
    std::cout << std::setprecision(std::numeric_limits<double>::max_digits10)
        << "{\n  \"meshes\": " << scene->mNumMeshes
        << ",\n  \"placements\": " << placement_count(*scene->mRootNode)
        << ",\n  \"faces\": " << faces
        << ",\n  \"cameras\": " << scene->mNumCameras
        << ",\n  \"lights\": " << scene->mNumLights
        << ",\n  \"bones\": " << bones
        << ",\n  \"clips\": " << scene->mNumAnimations
        << ",\n  \"max_uv_sets\": " << max_uv_sets
        << ",\n  \"rest_world_points\": ";
    print_points(world_points(*scene, nullptr, 0), "  ");
    if (argc == 2) {
        std::cout << ",\n  \"frames\": []\n}\n";
        return 0;
    }
    if (scene->mNumAnimations != 1) throw std::runtime_error("Expected one animation to sample");
    const auto &clip = *scene->mAnimations[0];
    if (clip.mTicksPerSecond <= 0) throw std::runtime_error("Expected a positive animation tick rate");
    if (clip.mNumMeshChannels || clip.mNumMorphMeshChannels) {
        throw std::runtime_error("Expected node animation channels only");
    }
    std::cout << ",\n  \"duration_seconds\": " << clip.mDuration / clip.mTicksPerSecond
        << ",\n  \"frames\": [\n";
    for (int arg = 2; arg < argc; arg++) {
        char *end;
        const double fraction = std::strtod(argv[arg], &end);
        if (end == argv[arg] || *end || !std::isfinite(fraction) || fraction < 0 || fraction > 1) {
            throw std::runtime_error("Expected a clip fraction in [0, 1]");
        }
        std::cout << "    {\n      \"fraction\": " << fraction << ",\n      \"world_points\": ";
        print_points(world_points(*scene, &clip, fraction * clip.mDuration), "      ");
        std::cout << "\n    }" << (arg + 1 == argc ? "\n" : ",\n");
    }
    std::cout << "  ]\n}\n";
    return 0;
} catch (const std::exception &error) {
    std::cerr << error.what() << '\n';
    return 1;
}
