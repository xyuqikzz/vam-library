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
        private static void Menu(FileBrowser browser)
        {
            UIPopup popup = browser.sortByPopup;
            if (popup == null) return;
            var state = State(browser);
            var values = new List<string>();
            var labels = new List<string>();
            for (int i = 0; i < popup.numPopupValues; i++)
            {
                string value = popup.popupValues[i];
                if (BrowserText.Mode(value) != null) continue;
                values.Add(value);
                labels.Add(popup.useDifferentDisplayValues ? popup.displayPopupValues[i] : value);
            }
            if (Active(browser))
            {
                AddMenuChoice(values, labels, BrowserText.Get(Author));
                AddMenuChoice(values, labels, BrowserText.MenuLabel(Folders, state.FolderFilter));
                AddMenuChoice(values, labels, BrowserText.MenuLabel(Tags, state.TagFilter));
                AddMenuChoice(values, labels, BrowserText.MenuLabel(MissingDeps, state.MissingDepsOnly));
                AddMenuChoice(values, labels, BrowserText.Get(Imported));
                AddMenuChoice(values, labels, BrowserText.Get(SizeDescending));
                AddMenuChoice(values, labels, BrowserText.Get(SizeAscending));
            }
            if (!values.SequenceEqual(popup.popupValues))
            {
                popup.numPopupValues = values.Count;
                for (int i = 0; i < values.Count; i++)
                {
                    popup.setPopupValue(i, values[i]);
                    popup.setDisplayPopupValue(i, labels[i]);
                }
            }
            popup.currentValueNoCallback = state.Mode == null ? browser.sortBy.ToString() : BrowserText.Get(state.Mode);
        }

        private static void AddMenuChoice(List<string> values, List<string> labels, string text)
        {
            values.Add(text);
            labels.Add(text);
        }

        [HarmonyPatch(typeof(FileBrowser), "SetTitle")]
        private static class TitlePatch
        {
            private static void Postfix(FileBrowser __instance, string __0)
            {
                var state = State(__instance);
                ClearFolderItems(__instance, state);
                ClearTagItems(__instance, state);
                state.BaseLabels.Clear();
                BrowserText.Refresh(Path.Combine(Paths.PluginPath, "VamLibrary.SceneBrowser/app-settings.tsv"));
                if (instance != null) instance.packageMeta.Refresh(PackageMetaPath, false);
                state.Scene = __0 == "Select Scene To Load" || __0 == "Select Scene For Merge";
                state.Restore = state.Scene;
                state.FolderFilter = false;
                state.TagFilter = false;
                state.SelectedTag = "";
                state.MissingDepsOnly = false;
                state.Mode = null;
                state.Folder = "";
                state.LastVisibleScenes = 0;
                ClearImportStatus(__instance);
                Menu(__instance);
            }
        }

        [HarmonyPatch(typeof(FileBrowser), "ShowInternal")]
        private static class ShowPatch
        {
            private static void Postfix(FileBrowser __instance)
            {
                var state = State(__instance);
                if (Active(__instance) && state.Restore)
                {
                    state.Restore = false;
                    if (instance != null) instance.packageMeta.Refresh(PackageMetaPath, false);
                    string mode = instance == null ? null : BrowserText.Mode(instance.lastSort.Value);
                    if (mode != Folders && mode != Tags && mode != MissingDeps) state.Mode = mode;
                    // 仅当桌面端已同步 package-meta.tsv 时恢复标签或缺失依赖筛选，缺失文件时优雅降级
                    bool metaAvailable = instance != null && instance.packageMeta.Available;
                    if (instance != null && instance.lastMissingDeps.Value && metaAvailable)
                        state.MissingDepsOnly = true;
                    if (instance != null && instance.lastFolders.Value)
                        ToggleFolders(__instance, true);
                    else if (instance != null && instance.lastTags.Value && metaAvailable)
                        ToggleTags(__instance, true);
                    if (state.Mode != null || state.FolderFilter || state.TagFilter || state.MissingDepsOnly || metaAvailable)
                        syncSort(__instance);
                    UpdateStatusMessage(__instance);
                }
                Menu(__instance);
            }
        }

        private static void ApplyMode(FileBrowser browser, string mode)
        {
            var state = State(browser);
            if (mode == Folders) ToggleFolders(browser, !state.FolderFilter);
            else if (mode == Tags) ToggleTags(browser, !state.TagFilter);
            else if (mode == MissingDeps) ToggleMissingDeps(browser, !state.MissingDepsOnly);
            else { state.Mode = mode; if (instance != null) instance.lastSort.Value = mode; }
            if (state.Mode == Imported && instance != null) instance.importTimes.Refresh(ImportTimesPath, true);
            syncSort(browser);
            Menu(browser);
            UpdateStatusMessage(browser);
        }

        private static void ToggleFolders(FileBrowser browser, bool enabled)
        {
            var state = State(browser);
            ClearFolderItems(browser, state);
            if (enabled && state.TagFilter)
            {
                ClearTagItems(browser, state);
                state.TagFilter = false;
                state.SelectedTag = "";
                if (instance != null) instance.lastTags.Value = false;
            }
            state.FolderFilter = enabled; state.Folder = "";
            if (instance != null) instance.lastFolders.Value = enabled;
            // 进入和退出目录浏览都重新加载完整场景集合
            state.Navigating = true;
            try { browser.GotoDirectory("Saves/scene", null, true, true); }
            finally { state.Navigating = false; }
        }

        private static void ToggleTags(FileBrowser browser, bool enabled)
        {
            var state = State(browser);
            ClearTagItems(browser, state);
            if (enabled && state.FolderFilter)
            {
                ClearFolderItems(browser, state);
                state.FolderFilter = false;
                state.Folder = "";
                if (instance != null) instance.lastFolders.Value = false;
            }
            state.TagFilter = enabled;
            state.SelectedTag = "";
            if (instance != null)
            {
                instance.lastTags.Value = enabled;
                if (enabled) instance.packageMeta.Refresh(PackageMetaPath, true);
            }
            state.Navigating = true;
            try { browser.GotoDirectory("Saves/scene", null, true, true); }
            finally { state.Navigating = false; }
        }

        private static void ToggleMissingDeps(FileBrowser browser, bool enabled)
        {
            var state = State(browser);
            ClearTagItems(browser, state);
            state.MissingDepsOnly = enabled;
            if (instance != null)
            {
                instance.lastMissingDeps.Value = enabled;
                if (enabled) instance.packageMeta.Refresh(PackageMetaPath, true);
            }
        }

        [HarmonyPatch(typeof(FileBrowser), "SetSortBy")]
        private static class SelectSortPatch
        {
            private static bool Prefix(FileBrowser __instance, string __0)
            {
                if (!Active(__instance)) return true;
                var state = State(__instance);
                string mode = BrowserText.Mode(__0);
                if (Active(__instance) && mode != null)
                {
                    ApplyMode(__instance, mode);
                    return false; // 自定义排序与筛选不写回 VaM 原生 SortBy 枚举
                }
                state.Mode = null;
                if (Active(__instance) && instance != null) instance.lastSort.Value = "";
                UpdateStatusMessage(__instance);
                // 原生 setter 在枚举值未变时会跳过刷新，此处主动触发
                syncSort(__instance);
                return true;
            }
        }

        [HarmonyPatch(typeof(FileBrowser), "SortFilesAndDirs")]
        private static class SortPatch
        {
            private static void Postfix(FileBrowser __instance, List<Item> __0)
            {
                if (!Active(__instance) || State(__instance).Mode == null) return;
                bool imported = State(__instance).Mode == Imported;
                bool size = State(__instance).Mode == SizeDescending || State(__instance).Mode == SizeAscending;
                bool descending = State(__instance).Mode == SizeDescending;
                if (imported && instance != null) instance.importTimes.Refresh(ImportTimesPath, false);
                __0.Sort(delegate(Item a, Item b)
                {
                    var ap = a.FileEntry as VarFileEntry;
                    var bp = b.FileEntry as VarFileEntry;
                    if (size)
                        return BrowserRules.CompareSize(
                            ap == null ? (long?)null : ap.Package.Size,
                            bp == null ? (long?)null : bp.Package.Size, descending,
                            ap == null ? null : ap.Package.Creator, a.Name, a.FullName,
                            bp == null ? null : bp.Package.Creator, b.Name, b.FullName);
                    if (imported)
                        return BrowserRules.CompareImported(
                            instance == null ? (long?)null : instance.importTimes.Find(ap == null ? null : ap.Package.Uid),
                            instance == null ? (long?)null : instance.importTimes.Find(bp == null ? null : bp.Package.Uid),
                            ap == null ? null : ap.Package.Creator, a.Name, a.FullName,
                            bp == null ? null : bp.Package.Creator, b.Name, b.FullName);
                    return BrowserRules.Compare(ap == null ? null : ap.Package.Creator, a.Name, a.FullName,
                        bp == null ? null : bp.Package.Creator, b.Name, b.FullName);
                });
            }
        }

    }
}
