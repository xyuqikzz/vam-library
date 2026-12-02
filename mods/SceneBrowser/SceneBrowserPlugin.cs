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
    [BepInPlugin("com.vamlibrary.scenebrowser", "VaM 管理增强插件", "1.3.0")]
    public sealed partial class SceneBrowserPlugin : BaseUnityPlugin
    {
        private const string PluginVersion = "1.3.0";
        private const string Author = "author";
        private const string Folders = "folders";
        private const string Tags = "tags";
        private const string MissingDeps = "missing-deps";
        private const string Imported = "imported";
        private const string SizeDescending = "size-desc";
        private const string SizeAscending = "size-asc";
        private static string MissingTimes { get { return BrowserText.Get("missing"); } }
        private static string InvalidTimes { get { return BrowserText.Get("invalid"); } }
        private static string rootPath;
        private static readonly Dictionary<string, string> PackageFolders = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        private static Action<FileBrowser, FileButton> hideButton;
        private static Action<FileBrowser> syncSort;
        private BepInEx.Configuration.ConfigEntry<string> lastSort;
        private BepInEx.Configuration.ConfigEntry<bool> lastFolders;
        private BepInEx.Configuration.ConfigEntry<bool> lastTags;
        private BepInEx.Configuration.ConfigEntry<bool> lastMissingDeps;
        private bool browserAvailable, launchAvailable;
        private const string FolderPrefix = "vamlibrary-folder:";
        private const string TagPrefix = "vamlibrary-tag:";
        // VaM 1.x 运行在 Unity CLR 2，不包含 ConditionalWeakTable。
        private static readonly List<BrowserState> States = new List<BrowserState>();
        private static readonly FieldInfo Sorted = AccessTools.Field(typeof(FileBrowser), "sortedFilesAndDirs");
        private static readonly FieldInfo Displayed = AccessTools.Field(typeof(FileBrowser), "displayedFileButtons");
        private static readonly PropertyInfo DirectoryEntryProperty = AccessTools.Property(typeof(Item), "DirectoryEntry");
        private static readonly MethodInfo SyncSort = AccessTools.Method(typeof(FileBrowser), "SyncSort");
        private static readonly MethodInfo CreateFile = AccessTools.Method(typeof(FileBrowser), "CreateFileButton");
        private static readonly MethodInfo HideButton = AccessTools.Method(typeof(FileBrowser), "HideButton");
        private static SceneBrowserPlugin instance;
        private Harmony harmony;
        private readonly ImportTimeIndex importTimes = new ImportTimeIndex();
        private readonly PackageMetaIndex packageMeta = new PackageMetaIndex();
        private float nextImportCheck;
        private float nextLaunchCheck;
        private static SuperController readyController;
        private static float sceneReadyAt;
        private SceneLaunchRequest pendingLaunch;
        private string pendingLaunchFile;
        private LaunchProgress launchProgress;
        private static string LaunchDirectory { get { return Path.Combine(Paths.PluginPath, "VamLibrary.SceneBrowser/scene-launch"); } }
        private static string Root { get { return rootPath; } }
        private static string ImportTimesPath { get { return Path.Combine(Paths.PluginPath, "VamLibrary.SceneBrowser/import-times.tsv"); } }
        private static string PackageMetaPath { get { return Path.Combine(Paths.PluginPath, "VamLibrary.SceneBrowser/package-meta.tsv"); } }

        private sealed class BrowserState
        {
            public BrowserState(FileBrowser browser) { Browser = new WeakReference(browser); }
            public readonly WeakReference Browser;
            public bool Scene;
            public string Mode;
            public string Folder = "";
            public bool Navigating;
            public bool FolderFilter;
            public bool TagFilter;
            public string SelectedTag = "";
            public bool MissingDepsOnly;
            public bool Restore;
            public List<BrowserRules.FolderLink> FolderLinks;
            public List<Item> FolderItems;
            public List<string> TagLinks;
            public List<Item> TagItems;
            public int LastVisibleScenes;
            // 缓存场景按钮原始展示文案，用于幂等附加或清除缺失依赖角标。
            public readonly Dictionary<FileButton, string> BaseLabels = new Dictionary<FileButton, string>();
        }

        private void Awake()
        {
            instance = this;
            rootPath = Path.GetFullPath(Path.Combine(Paths.GameRootPath, "AddonPackages")).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
            lastSort = Config.Bind("Browser", "LastSceneSort", "", "Last scene sort (independent of game preferences).");
            lastFolders = Config.Bind("Browser", "FolderFilter", false, "Restore folder browsing at AddonPackages root.");
            lastTags = Config.Bind("Browser", "TagFilter", false, "Restore tag browsing at all-tags root.");
            lastMissingDeps = Config.Bind("Browser", "MissingDepsFilter", false, "Restore missing-dependency filter.");
            harmony = new Harmony("com.vamlibrary.scenebrowser");
            try
            {
                CheckBrowserContract();
                hideButton = (Action<FileBrowser, FileButton>)Delegate.CreateDelegate(typeof(Action<FileBrowser, FileButton>), HideButton);
                syncSort = (Action<FileBrowser>)Delegate.CreateDelegate(typeof(Action<FileBrowser>), SyncSort);
                foreach (Type patch in new[] { typeof(TitlePatch), typeof(ShowPatch), typeof(SelectSortPatch), typeof(SortPatch), typeof(NavigatePatch), typeof(FolderClickPatch), typeof(HidePatch), typeof(DisplayPatch) })
                    harmony.CreateClassProcessor(patch).Patch();
                browserAvailable = true;
            }
            catch (Exception e) { harmony.UnpatchSelf(); Logger.LogError(e); }
            try
            {
                CheckLaunchContract();
                harmony.CreateClassProcessor(typeof(SceneLaunchReady)).Patch();
                launchAvailable = true;
            }
            catch (Exception e) { Logger.LogError(e); }
            WriteStatus();
            Logger.LogInfo("VaM 管理增强插件 " + PluginVersion + ": browser=" + browserAvailable + ", launch=" + launchAvailable);
        }

        private void WriteStatus()
        {
            try
            {
                string directory = Path.Combine(Paths.PluginPath, "VamLibrary.SceneBrowser");
                Directory.CreateDirectory(directory);
                string target = Path.Combine(directory, "plugin-status.tsv");
                string temp = target + ".tmp";
                File.WriteAllText(temp, "# VAM Library plugin status v1\nversion\t" + PluginVersion + "\nbrowser\t" + (browserAvailable ? "ok" : "unavailable") + "\nlaunch\t" + (launchAvailable ? "ok" : "unavailable") + "\n", new UTF8Encoding(false));
                if (File.Exists(target)) File.Replace(temp, target, null); else File.Move(temp, target);
            }
            catch (Exception e) { Logger.LogWarning(e); }
        }

        private void OnDestroy()
        {
            if (harmony != null) harmony.UnpatchSelf();
            States.Clear();
            PackageFolders.Clear();
            readyController = null;
        }

        private void Update()
        {
            if (launchAvailable)
            {
                try { CheckSceneLaunch(); }
                catch (Exception e)
                {
                    launchAvailable = false;
                    Logger.LogError(e);
                    if (pendingLaunch != null)
                    {
                        try { FinishLaunch("error", "internal", e.Message); }
                        catch (Exception completionError) { Logger.LogWarning(completionError); }
                    }
                    WriteStatus();
                }
            }
            if (!browserAvailable) return;
            if (Time.unscaledTime < nextImportCheck) return;
            nextImportCheck = Time.unscaledTime + 1f;
            var openScenes = new List<FileBrowser>();
            var importedBrowsers = new List<FileBrowser>();
            foreach (var state in States)
            {
                var browser = state.Browser.Target as FileBrowser;
                if (browser != null && state.Scene && !browser.IsHidden())
                {
                    openScenes.Add(browser);
                    if (state.Mode == Imported) importedBrowsers.Add(browser);
                }
            }
            if (openScenes.Count == 0) return;
            bool metaChanged = packageMeta.Refresh(PackageMetaPath, false);
            bool timesChanged = importedBrowsers.Count > 0 && importTimes.Refresh(ImportTimesPath, false);
            if (metaChanged)
            {
                foreach (var browser in openScenes)
                {
                    ClearTagItems(browser, State(browser));
                    syncSort(browser);
                }
            }
            else if (timesChanged)
            {
                foreach (var browser in importedBrowsers) syncSort(browser);
            }
            foreach (var browser in openScenes) UpdateStatusMessage(browser);
        }

        private static void UpdateStatusMessage(FileBrowser browser)
        {
            if (browser.statusField == null || instance == null) return;
            var state = State(browser);
            string warning = null;
            if (state.Mode == Imported)
            {
                warning = instance.importTimes.Error != null ? InvalidTimes : instance.importTimes.Count == 0 ? MissingTimes : null;
            }
            if (warning == null && (state.TagFilter || state.MissingDepsOnly))
            {
                if (instance.packageMeta.Error != null) warning = BrowserText.Get("meta-invalid");
                else if (!instance.packageMeta.Available) warning = BrowserText.Get("meta-missing");
                else if (state.TagFilter && string.IsNullOrEmpty(state.SelectedTag) && (state.TagItems == null || state.TagItems.Count == 0))
                    warning = BrowserText.Get("meta-missing");
                else if (state.MissingDepsOnly && !state.TagFilter && state.LastVisibleScenes == 0)
                    warning = BrowserText.Get("missing-deps-empty");
            }
            if (warning != null) browser.statusField.text = warning;
            else if (BrowserText.IsPluginStatus(browser.statusField.text)) browser.statusField.text = "";
        }

        private static void ClearImportStatus(FileBrowser browser)
        {
            if (browser.statusField != null && BrowserText.IsPluginStatus(browser.statusField.text))
                browser.statusField.text = "";
        }

        private static BrowserState State(FileBrowser browser)
        {
            for (int i = States.Count - 1; i >= 0; i--)
            {
                object target = States[i].Browser.Target;
                if (ReferenceEquals(target, browser)) return States[i];
                if (target == null) States.RemoveAt(i);
            }
            var state = new BrowserState(browser);
            States.Add(state);
            return state;
        }
        private static bool Active(FileBrowser browser) { return State(browser).Scene && !browser.selectDirectory; }

    }
}
