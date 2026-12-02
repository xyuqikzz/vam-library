using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using BepInEx;
using HarmonyLib;
using MVR.FileManagement;
using uFileBrowser;
using UnityEngine;
using Item = uFileBrowser.FileBrowser.FileAndDirInfo;

namespace VamLibrary.SceneBrowser
{
    public sealed partial class SceneBrowserPlugin
    {
        private static void ClearFolderItems(FileBrowser browser, BrowserState state)
        {
            if (state.FolderItems == null) return;
            var displayed = (HashSet<FileButton>)Displayed.GetValue(browser);
            foreach (var item in state.FolderItems)
            {
                if (item.button == null) continue;
                if (displayed != null) displayed.Remove(item.button);
                item.button.gameObject.SetActive(false);
                UnityEngine.Object.Destroy(item.button.gameObject);
            }
            state.FolderItems = null;
            state.FolderLinks = null;
        }

        private static void ClearTagItems(FileBrowser browser, BrowserState state)
        {
            if (state.TagItems == null) return;
            var displayed = (HashSet<FileButton>)Displayed.GetValue(browser);
            foreach (var item in state.TagItems)
            {
                if (item.button == null) continue;
                if (displayed != null) displayed.Remove(item.button);
                item.button.gameObject.SetActive(false);
                UnityEngine.Object.Destroy(item.button.gameObject);
            }
            state.TagItems = null;
            state.TagLinks = null;
        }

        private static List<Item> FolderItems(FileBrowser browser, BrowserState state)
        {
            if (state.FolderItems != null) return state.FolderItems;
            var links = state.FolderLinks ?? BrowserRules.ListFolders(Root, state.Folder);
            state.FolderLinks = links;
            state.FolderItems = new List<Item>();
            try
            {
                foreach (var link in links)
                {
                    string full = BrowserRules.ResolveFolder(Root, link.RelativePath);
                    var item = CreateNavigationItem(full);
                    item.button = (FileButton)CreateFile.Invoke(browser, new object[] {
                        link.Label, full, true, false, false, false, false, false, false });
                    state.FolderItems.Add(item);
                    // 场景选择器会截去扩展名，此处还原导航卡片的完整标签文本
                    item.button.text = link.Label;
                    item.button.textLowerInvariant = link.Label.ToLowerInvariant();
                    if (item.button.label != null) item.button.label.text = link.Label;
                    item.button.fullPath = FolderPrefix + link.RelativePath;
                    item.button.gameObject.SetActive(false);
                    item.button.transform.SetParent(browser.fileContent, false);
                }
                return state.FolderItems;
            }
            catch { ClearFolderItems(browser, state); throw; }
        }

        private static Item CreateTagNavigationButton(FileBrowser browser, string label, string tagTarget)
        {
            var item = CreateNavigationItem(Root);
            item.button = (FileButton)CreateFile.Invoke(browser, new object[] {
                label, Root, true, false, false, false, false, false, false });
            item.button.text = label;
            item.button.textLowerInvariant = label.ToLowerInvariant();
            if (item.button.label != null) item.button.label.text = label;
            item.button.fullPath = TagPrefix + tagTarget;
            item.button.gameObject.SetActive(false);
            item.button.transform.SetParent(browser.fileContent, false);
            return item;
        }

        private static bool ListEqualsOrdinal(List<string> a, List<string> b)
        {
            if (a == null || b == null || a.Count != b.Count) return false;
            for (int i = 0; i < a.Count; i++)
                if (!string.Equals(a[i], b[i], StringComparison.Ordinal)) return false;
            return true;
        }

        private static List<Item> EnsureTagItems(FileBrowser browser, BrowserState state, List<string> targets, List<string> labels)
        {
            if (state.TagItems != null && ListEqualsOrdinal(state.TagLinks, targets))
            {
                for (int i = 0; i < state.TagItems.Count; i++)
                {
                    var button = state.TagItems[i].button;
                    if (button == null || button.text == labels[i]) continue;
                    button.text = labels[i];
                    button.textLowerInvariant = labels[i].ToLowerInvariant();
                    if (button.label != null) button.label.text = labels[i];
                }
                return state.TagItems;
            }
            ClearTagItems(browser, state);
            state.TagLinks = new List<string>(targets);
            state.TagItems = new List<Item>(targets.Count);
            try
            {
                for (int i = 0; i < targets.Count; i++)
                    state.TagItems.Add(CreateTagNavigationButton(browser, labels[i], targets[i]));
                return state.TagItems;
            }
            catch { ClearTagItems(browser, state); throw; }
        }

        private static Item CreateNavigationItem(string full)
        {
            var item = new Item(new SystemDirectoryEntry(full), Path.GetDirectoryName(full));
            // 虚拟导航卡片不关联 FileEntry/DirectoryEntry，确保原生搜索与收藏过滤不隐藏返回入口
            DirectoryEntryProperty.SetValue(item, null, null);
            return item;
        }

        private static void NavigateFolder(FileBrowser browser, string folder)
        {
            BrowserRules.ResolveFolder(Root, folder);
            // 先验证新目录有效，再销毁现有导航卡片
            var links = BrowserRules.ListFolders(Root, folder);
            var state = State(browser);
            ClearFolderItems(browser, state);
            state.Folder = folder;
            state.FolderLinks = links;
            syncSort(browser);
            UpdateStatusMessage(browser);
        }

        private static void NavigateTag(FileBrowser browser, string tag)
        {
            var state = State(browser);
            ClearTagItems(browser, state);
            state.SelectedTag = tag ?? "";
            syncSort(browser);
            UpdateStatusMessage(browser);
        }

        private static string FolderOf(VarPackage package)
        {
            string folder;
            if (!PackageFolders.TryGetValue(package.FullPath, out folder))
                PackageFolders[package.FullPath] = folder = BrowserRules.PackageFolder(Root, package.FullPath);
            return folder;
        }

        private static int MissingCountOf(VarFileEntry entry)
        {
            if (entry == null || instance == null || !instance.packageMeta.Available) return 0;
            return instance.packageMeta.MissingCount(entry.Package.Uid);
        }

        private static void ApplyMissingBadge(BrowserState state, Item item)
        {
            if (item == null || item.button == null) return;
            var entry = item.FileEntry as VarFileEntry;
            if (entry == null) return;
            var labelComp = item.button.label;
            if (labelComp == null) return;
            string baseLabel;
            if (!state.BaseLabels.TryGetValue(item.button, out baseLabel))
            {
                baseLabel = labelComp.text ?? item.button.text ?? "";
                state.BaseLabels[item.button] = baseLabel;
            }
            int missing = MissingCountOf(entry);
            string expected = missing > 0 ? baseLabel + BrowserText.FormatMissingBadge(missing) : baseLabel;
            if (labelComp.text != expected) labelComp.text = expected;
        }

        [HarmonyPatch(typeof(FileBrowser), "GotoDirectory")]
        private static class NavigatePatch
        {
            private static bool Prefix(FileBrowser __instance, string __0)
            {
                var state = State(__instance);
                if (Active(__instance) && __0 != null && __0.StartsWith(FolderPrefix, StringComparison.Ordinal))
                {
                    string folder = __0.Substring(FolderPrefix.Length);
                    try
                    {
                        NavigateFolder(__instance, folder);
                    }
                    catch (Exception e) { instance.Logger.LogError(e); }
                    return false;
                }
                if (Active(__instance) && __0 != null && __0.StartsWith(TagPrefix, StringComparison.Ordinal))
                {
                    string tag = __0.Substring(TagPrefix.Length);
                    try
                    {
                        NavigateTag(__instance, tag);
                    }
                    catch (Exception e) { if (instance != null) instance.Logger.LogError(e); }
                    return false;
                }
                if ((state.FolderFilter || state.TagFilter) && !state.Navigating)
                {
                    state.FolderFilter = false;
                    state.TagFilter = false;
                    state.SelectedTag = "";
                    if (instance != null)
                    {
                        instance.lastFolders.Value = false;
                        instance.lastTags.Value = false;
                    }
                    ClearFolderItems(__instance, state);
                    ClearTagItems(__instance, state);
                    Menu(__instance);
                    UpdateStatusMessage(__instance);
                }
                return true;
            }
        }

        [HarmonyPatch(typeof(FileBrowser), "OnFileClick")]
        private static class FolderClickPatch
        {
            private static bool Prefix(FileBrowser __instance, FileButton __0)
            {
                if (!Active(__instance) || __0 == null || __0.fullPath == null) return true;
                var state = State(__instance);
                if (state.FolderFilter && __0.fullPath.StartsWith(FolderPrefix, StringComparison.Ordinal))
                {
                    try
                    {
                        NavigateFolder(__instance, __0.fullPath.Substring(FolderPrefix.Length));
                    }
                    catch (Exception e)
                    {
                        if (instance != null) instance.Logger.LogError(e);
                        if (__instance.statusField != null) __instance.statusField.text = BrowserText.Get("folder-error");
                    }
                    return false;
                }
                if (state.TagFilter && __0.fullPath.StartsWith(TagPrefix, StringComparison.Ordinal))
                {
                    try
                    {
                        NavigateTag(__instance, __0.fullPath.Substring(TagPrefix.Length));
                    }
                    catch (Exception e)
                    {
                        if (instance != null) instance.Logger.LogError(e);
                    }
                    return false;
                }
                return true;
            }
        }

        [HarmonyPatch(typeof(FileBrowser), "Hide")]
        private static class HidePatch
        {
            private static void Postfix(FileBrowser __instance)
            {
                var state = State(__instance);
                ClearFolderItems(__instance, state);
                ClearTagItems(__instance, state);
                state.BaseLabels.Clear();
            }
        }

        [HarmonyPatch(typeof(FileBrowser), "SyncDisplayed")]
        private static class DisplayPatch
        {
            private static void Prefix(FileBrowser __instance, out List<Item> __state)
            {
                __state = null;
                if (!Active(__instance)) return;
                var state = State(__instance);
                var all = (List<Item>)Sorted.GetValue(__instance);
                if (all == null) return;

                bool filtering = state.FolderFilter || state.TagFilter || state.MissingDepsOnly;
                if (!filtering)
                {
                    state.LastVisibleScenes = all.Count;
                    if (instance != null && (instance.packageMeta.Available || state.BaseLabels.Count > 0))
                    {
                        for (int i = 0; i < all.Count; i++) ApplyMissingBadge(state, all[i]);
                    }
                    return;
                }

                List<Item> visible;
                int visibleScenes = 0;

                if (state.FolderFilter)
                {
                    // 场景选择器无侧边栏，文件夹卡片参与主网格与原生分页
                    visible = new List<Item>(FolderItems(__instance, state));
                    var counts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
                    foreach (var item in all)
                    {
                        var entry = item.FileEntry as VarFileEntry;
                        bool passesMissing = !state.MissingDepsOnly || MissingCountOf(entry) > 0;
                        string folder = (entry == null || !passesMissing) ? null : FolderOf(entry.Package);
                        string child = BrowserRules.ChildFolder(state.Folder, folder);
                        if (child != null) { int count; counts.TryGetValue(child, out count); counts[child] = count + 1; }
                        bool keep = entry != null && passesMissing && string.Equals(folder, state.Folder, StringComparison.OrdinalIgnoreCase);
                        if (keep)
                        {
                            ApplyMissingBadge(state, item);
                            visible.Add(item);
                            visibleScenes++;
                        }
                        else if (item.button != null) hideButton(__instance, item.button);
                    }
                    for (int i = 0; i < state.FolderItems.Count; i++)
                    {
                        var link = state.FolderLinks[i];
                        if (link.Navigation) continue;
                        int count; counts.TryGetValue(link.RelativePath, out count);
                        var button = state.FolderItems[i].button;
                        string label = link.Label + " · " + count;
                        if (button.text == label) continue;
                        button.text = label; button.textLowerInvariant = label.ToLowerInvariant();
                        if (button.label != null) button.label.text = label;
                    }
                }
                else if (state.TagFilter)
                {
                    if (string.IsNullOrEmpty(state.SelectedTag))
                    {
                        // 全部标签根视图：按当前可用场景统计各标签数量并生成虚拟标签导航卡片
                        var tagCounts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
                        var canonicalTags = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                        foreach (var item in all)
                        {
                            if (item.button != null) hideButton(__instance, item.button);
                            var entry = item.FileEntry as VarFileEntry;
                            if (entry == null || instance == null || !instance.packageMeta.Available) continue;
                            var meta = instance.packageMeta.Find(entry.Package.Uid);
                            if (meta == null || meta.Tags.Length == 0) continue;
                            if (state.MissingDepsOnly && meta.MissingDependencies <= 0) continue;
                            for (int i = 0; i < meta.Tags.Length; i++)
                            {
                                string tag = meta.Tags[i];
                                if (!canonicalTags.ContainsKey(tag)) canonicalTags[tag] = tag;
                                int c; tagCounts.TryGetValue(tag, out c); tagCounts[tag] = c + 1;
                            }
                        }
                        var sortedTags = new List<string>(canonicalTags.Values);
                        sortedTags.Sort(BrowserRules.CompareName);
                        var labels = new List<string>(sortedTags.Count);
                        string prefix = BrowserText.Get("tag-prefix");
                        for (int i = 0; i < sortedTags.Count; i++)
                        {
                            int c; tagCounts.TryGetValue(sortedTags[i], out c);
                            labels.Add(prefix + sortedTags[i] + " · " + c);
                        }
                        visible = new List<Item>(EnsureTagItems(__instance, state, sortedTags, labels));
                    }
                    else
                    {
                        // 已进入具体标签：顶部显示返回全部标签入口，下方展示命中场景
                        var navTargets = new List<string>(1);
                        navTargets.Add("");
                        var navLabels = new List<string>(1);
                        navLabels.Add(BrowserText.Get("tag-root"));
                        visible = new List<Item>(EnsureTagItems(__instance, state, navTargets, navLabels));
                        foreach (var item in all)
                        {
                            var entry = item.FileEntry as VarFileEntry;
                            bool hasTag = entry != null && instance != null && instance.packageMeta.Available &&
                                instance.packageMeta.HasTag(entry.Package.Uid, state.SelectedTag);
                            bool passesMissing = !state.MissingDepsOnly || MissingCountOf(entry) > 0;
                            if (hasTag && passesMissing)
                            {
                                ApplyMissingBadge(state, item);
                                visible.Add(item);
                                visibleScenes++;
                            }
                            else if (item.button != null) hideButton(__instance, item.button);
                        }
                    }
                }
                else
                {
                    // 仅开启缺失依赖筛选
                    visible = new List<Item>();
                    foreach (var item in all)
                    {
                        var entry = item.FileEntry as VarFileEntry;
                        if (entry != null && MissingCountOf(entry) > 0)
                        {
                            ApplyMissingBadge(state, item);
                            visible.Add(item);
                            visibleScenes++;
                        }
                        else if (item.button != null) hideButton(__instance, item.button);
                    }
                }

                state.LastVisibleScenes = visibleScenes;
                // 在原生分页/搜索/收藏之前临时替换显示列表，绝不修改 cachedFiles
                __state = all;
                Sorted.SetValue(__instance, visible);
            }

            private static void Finalizer(FileBrowser __instance, List<Item> __state)
            {
                if (__state != null) Sorted.SetValue(__instance, __state);
            }
        }
    }
}
