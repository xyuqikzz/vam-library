using System;
using System.IO;
using System.Text;

namespace VamLibrary.SceneBrowser
{
    public static class BrowserText
    {
        public static bool English;
        private static long stamp = -1, size = -1;
        // 前 7 项为排序/筛选菜单模式标识，后续为状态提示与虚拟导航文案
        private const int ModeCount = 7;
        private static readonly string[] Ids = {
            "author", "folders", "tags", "missing-deps", "imported", "size-desc", "size-asc",
            "missing", "invalid", "root", "parent", "folder", "folder-error",
            "tag-root", "tag-prefix", "meta-missing", "meta-invalid", "missing-deps-empty"
        };
        private static readonly string[] Chinese = {
            "作者 A–Z", "按文件夹浏览", "按标签浏览", "仅看缺少依赖", "入库时间", "资源包大小（大到小）", "资源包大小（小到大）",
            "暂无入库记录，在软件中入库或刷新资源后自动更新。", "读取入库时间失败，请在软件中刷新资源。", "返回 AddonPackages 根目录", ".. / 返回上一级", "[文件夹] ", "没能读取文件夹，请重新打开场景选择器。",
            ".. / 返回全部标签", "[标签] ", "暂无标签或依赖元数据，请在软件中刷新资源或为包添加标签。", "读取标签与依赖元数据失败，请在软件中刷新资源。", "当前未发现缺少依赖的场景包。"
        };
        private static readonly string[] EnglishText = {
            "Creator A–Z", "Browse by folder", "Browse by tag", "Missing dependencies only", "Import time", "Package size (largest first)", "Package size (smallest first)",
            "No import records yet. Add or refresh resources in the app.", "Could not read import times. Refresh resources in the app.", "Back to AddonPackages", ".. / Parent folder", "[Folder] ", "Could not read this folder. Reopen the scene browser.",
            ".. / All tags", "[Tag] ", "No tags or dependency metadata yet. Refresh resources or add tags in the app.", "Could not read tag and dependency metadata. Refresh resources in the app.", "No scene packages with missing dependencies."
        };

        public static string Get(string id)
        {
            int i = Array.IndexOf(Ids, id);
            return i < 0 ? id : (English ? EnglishText[i] : Chinese[i]);
        }

        public static string MenuLabel(string id, bool active)
        {
            string label = Get(id);
            return active ? "✓ " + label : label;
        }

        public static string FormatMissingBadge(int count)
        {
            if (count <= 0) return "";
            return English ? (" [Missing " + count + " deps]") : (" [缺 " + count + " 依赖]");
        }

        public static string Mode(string label)
        {
            if (string.IsNullOrEmpty(label)) return null;
            if (label.StartsWith("✓ ", StringComparison.Ordinal)) label = label.Substring(2);
            for (int i = 0; i < ModeCount; i++)
                if (label == Ids[i] || label == Chinese[i] || label == EnglishText[i]) return Ids[i];
            return null;
        }

        public static bool IsImportStatus(string label)
        {
            return IsPluginStatus(label);
        }

        public static bool IsPluginStatus(string label)
        {
            if (string.IsNullOrEmpty(label)) return false;
            int[] statusIndices = { 7, 8, 15, 16, 17 };
            for (int k = 0; k < statusIndices.Length; k++)
            {
                int idx = statusIndices[k];
                if (label == Chinese[idx] || label == EnglishText[idx]) return true;
            }
            return false;
        }

        public static void Refresh(string path)
        {
            try
            {
                var info = new FileInfo(path);
                if (!info.Exists) { English = false; stamp = size = -1; return; }
                if (stamp == info.LastWriteTimeUtc.Ticks && size == info.Length) return;
                if (info.Length > 4096) return;
                string[] lines = File.ReadAllText(path, Encoding.UTF8).Replace("\r\n", "\n").TrimEnd('\n').Split('\n');
                if (lines.Length != 2 || lines[0] != "# VAM Library app settings v1" ||
                    (lines[1] != "language\ten-US" && lines[1] != "language\tzh-CN")) return;
                English = lines[1] == "language\ten-US";
                stamp = info.LastWriteTimeUtc.Ticks; size = info.Length;
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }
}
