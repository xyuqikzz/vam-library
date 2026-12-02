using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Text;

namespace VamLibrary.SceneBrowser
{
    /// <summary>单个资源包的桌面端同步元数据（标签与缺失依赖数量）。</summary>
    public sealed class PackageMetaEntry
    {
        public readonly string[] Tags;
        public readonly int MissingDependencies;

        public PackageMetaEntry(string[] tags, int missingDependencies)
        {
            Tags = tags ?? new string[0];
            MissingDependencies = missingDependencies < 0 ? 0 : missingDependencies;
        }

        public bool HasTag(string tag)
        {
            if (string.IsNullOrEmpty(tag) || Tags.Length == 0) return false;
            for (int i = 0; i < Tags.Length; i++)
                if (string.Equals(Tags[i], tag, StringComparison.OrdinalIgnoreCase)) return true;
            return false;
        }
    }

    public sealed class PackageMetaIndex
    {
        public const string Header = "# VAM Library package metadata v1";
        private const long MaxBytes = 32L * 1024 * 1024;
        private Dictionary<string, PackageMetaEntry> entries = new Dictionary<string, PackageMetaEntry>(StringComparer.OrdinalIgnoreCase);
        private string[] sortedTags = new string[0];
        private long stamp = -1;
        private long size = -1;

        public bool Available { get; private set; }
        public string Error { get; private set; }
        public int Count { get { return entries.Count; } }

        public PackageMetaEntry Find(string uid)
        {
            if (string.IsNullOrEmpty(uid)) return null;
            PackageMetaEntry entry;
            return entries.TryGetValue(uid, out entry) ? entry : null;
        }

        public bool HasTag(string uid, string tag)
        {
            var entry = Find(uid);
            return entry != null && entry.HasTag(tag);
        }

        public int MissingCount(string uid)
        {
            var entry = Find(uid);
            return entry == null ? 0 : entry.MissingDependencies;
        }

        public string[] AllTags()
        {
            return sortedTags;
        }

        public bool Refresh(string path, bool force)
        {
            if (string.IsNullOrEmpty(path)) return ClearIfNeeded();
            try
            {
                var info = new FileInfo(path);
                if (!info.Exists) return ClearIfNeeded();
                if (!force && Available && Error == null && stamp == info.LastWriteTimeUtc.Ticks && size == info.Length)
                    return false;
                if (info.Length > MaxBytes)
                    throw new FormatException("Metadata snapshot exceeds maximum size.");
                string content;
                using (var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (var reader = new StreamReader(stream, Encoding.UTF8, true))
                    content = reader.ReadToEnd();
                var parsed = Parse(content);
                entries = parsed;
                sortedTags = CollectTags(parsed);
                stamp = info.LastWriteTimeUtc.Ticks;
                size = info.Length;
                Available = true;
                Error = null;
                return true;
            }
            catch (FormatException e)
            {
                Error = e.Message;
                return false;
            }
            catch (IOException e)
            {
                Error = e.Message;
                return false;
            }
            catch (UnauthorizedAccessException e)
            {
                Error = e.Message;
                return false;
            }
        }

        private bool ClearIfNeeded()
        {
            bool changed = Available || entries.Count > 0 || Error != null;
            entries = new Dictionary<string, PackageMetaEntry>(StringComparer.OrdinalIgnoreCase);
            sortedTags = new string[0];
            stamp = -1;
            size = -1;
            Available = false;
            Error = null;
            return changed;
        }

        public static Dictionary<string, PackageMetaEntry> Parse(string text)
        {
            if (text == null) throw new FormatException("Empty metadata snapshot.");
            if (text.Length > 0 && text[0] == '\uFEFF') text = text.Substring(1);
            string normalized = text.Replace("\r\n", "\n").Replace('\r', '\n');
            string[] lines = normalized.Split('\n');
            if (lines.Length == 0 || lines[0] != Header)
                throw new FormatException("Invalid package metadata header.");
            var map = new Dictionary<string, PackageMetaEntry>(StringComparer.OrdinalIgnoreCase);
            for (int i = 1; i < lines.Length; i++)
            {
                string line = lines[i];
                if (line.Length == 0) continue;
                string[] parts = line.Split('\t');
                if (parts.Length != 3) throw new FormatException("Invalid metadata row column count.");
                string id = parts[0].Trim();
                if (id.Length == 0) throw new FormatException("Empty package id.");
                int missing;
                if (!int.TryParse(parts[2], NumberStyles.None, CultureInfo.InvariantCulture, out missing) || missing < 0)
                    throw new FormatException("Invalid missing dependency count.");
                string[] tags = ParseTags(parts[1]);
                PackageMetaEntry existing;
                if (map.TryGetValue(id, out existing))
                {
                    tags = MergeTags(existing.Tags, tags);
                    if (existing.MissingDependencies > missing) missing = existing.MissingDependencies;
                }
                map[id] = new PackageMetaEntry(tags, missing);
            }
            return map;
        }

        private static string[] ParseTags(string csv)
        {
            if (string.IsNullOrEmpty(csv)) return new string[0];
            string[] raw = csv.Split(',');
            var result = new List<string>(raw.Length);
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            for (int i = 0; i < raw.Length; i++)
            {
                string tag = raw[i].Trim();
                if (tag.Length == 0 || !seen.Add(tag)) continue;
                result.Add(tag);
            }
            result.Sort(BrowserRules.CompareName);
            return result.ToArray();
        }

        private static string[] MergeTags(string[] a, string[] b)
        {
            var result = new List<string>(a.Length + b.Length);
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            for (int i = 0; i < a.Length; i++) if (seen.Add(a[i])) result.Add(a[i]);
            for (int i = 0; i < b.Length; i++) if (seen.Add(b[i])) result.Add(b[i]);
            result.Sort(BrowserRules.CompareName);
            return result.ToArray();
        }

        private static string[] CollectTags(Dictionary<string, PackageMetaEntry> map)
        {
            var tags = new List<string>();
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var entry in map.Values)
            {
                for (int i = 0; i < entry.Tags.Length; i++)
                {
                    string tag = entry.Tags[i];
                    if (seen.Add(tag)) tags.Add(tag);
                }
            }
            tags.Sort(BrowserRules.CompareName);
            return tags.ToArray();
        }
    }
}
