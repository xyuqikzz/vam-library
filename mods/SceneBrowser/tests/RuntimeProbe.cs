using System;
using System.IO;
using System.Reflection;

class RuntimeProbe
{
    static int Main(string[] args)
    {
        string root = args[0];
        AppDomain.CurrentDomain.AssemblyResolve += delegate(object sender, ResolveEventArgs e)
        {
            string name = new AssemblyName(e.Name).Name + ".dll";
            foreach (string directory in new[] { "VaM_Data/Managed", "BepInEx/core" })
            {
                string path = Path.Combine(Path.Combine(root, directory), name);
                if (File.Exists(path)) return Assembly.LoadFrom(path);
            }
            return null;
        };
        try
        {
            Console.WriteLine("Game Mono CLR: " + Environment.Version);
            var assembly = Assembly.LoadFrom(args[1]);
            foreach (Type type in assembly.GetTypes())
            {
                // Force resolving members as well as type names: the original
                // plugin failed here because ConditionalWeakTable is absent.
                type.GetFields(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static | BindingFlags.Instance);
                type.GetMethods(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static | BindingFlags.Instance);
            }
            var plugin = assembly.GetType("VamLibrary.SceneBrowser.SceneBrowserPlugin", true);
            System.Runtime.CompilerServices.RuntimeHelpers.RunClassConstructor(plugin.TypeHandle);
            plugin.GetMethod("CheckBrowserContract", BindingFlags.Static | BindingFlags.NonPublic).Invoke(null, null);
            plugin.GetMethod("CheckLaunchContract", BindingFlags.Static | BindingFlags.NonPublic).Invoke(null, null);
            Console.WriteLine("PASS: runtime browser and launch contracts");
            // Exercise the state factory without instantiating a Unity component.
            var state = plugin.GetMethod("State", BindingFlags.Static | BindingFlags.NonPublic);
            if (state.Invoke(null, new object[] { null }) == null) throw new Exception("State factory failed");
            Console.WriteLine("PASS: plugin types, static initialization and browser state load in game Mono");
            var harmonyAssembly = Assembly.LoadFrom(Path.Combine(root, "BepInEx/core/0Harmony.dll"));
            var harmonyType = harmonyAssembly.GetType("HarmonyLib.Harmony", true);
            var harmony = Activator.CreateInstance(harmonyType, new object[] { "com.vamlibrary.runtime-test" });
            harmonyType.GetMethod("PatchAll", new[] { typeof(Assembly) }).Invoke(harmony, new object[] { assembly });
            int count = 0;
            foreach (object method in (System.Collections.IEnumerable)harmonyType.GetMethod("GetPatchedMethods").Invoke(harmony, null)) count++;
            if (count != 9) throw new Exception("Expected 9 runtime hooks, got " + count);
            harmonyType.GetMethod("UnpatchSelf").Invoke(harmony, null);
            Console.WriteLine("PASS: all 9 scene browser and scene launch Harmony hooks applied and removed in game Mono");
            foreach (string removed in new[] { "ZipLookupOptimization", "LoadingTelemetry", "LoadMetrics", "NativeDecompression" })
                if (assembly.GetType("VamLibrary.SceneBrowser." + removed) != null) throw new Exception("Removed feature remains: " + removed);
            if (plugin.GetMethod("UpdateTelemetry", BindingFlags.NonPublic | BindingFlags.Instance) != null)
                throw new Exception("Loading overlay update remains");
            if (plugin.GetMethod("ApplyDecompression", BindingFlags.NonPublic | BindingFlags.Instance) != null)
                throw new Exception("Native decompression setting remains");
            Console.WriteLine("PASS: no native decompression, loading statistics or lookup optimization");
            var launchType = assembly.GetType("VamLibrary.SceneBrowser.SceneLaunchRequest", true);
            long now = (long)launchType.GetProperty("Now").GetValue(null, null);
            string launchText = "# VAM Library scene launch v2\nabc-1\n" + now + "\n作者.Scene.1:/Saves/scene/中文 场景.json\n";
            object request = launchType.GetMethod("Parse").Invoke(null, new object[] { launchText, "abc-1", now, now });
            if ((string)launchType.GetField("Scene").GetValue(request) != "作者.Scene.1:/Saves/scene/中文 场景.json") throw new Exception("Scene launch wire contract failed in game Mono");
            Console.WriteLine("PASS: scene launch Unicode request parsed in game Mono");
            var rules = assembly.GetType("VamLibrary.SceneBrowser.BrowserRules", true);
            var indexType = assembly.GetType("VamLibrary.SceneBrowser.ImportTimeIndex", true);
            var parsed = (System.Collections.IDictionary)indexType.GetMethod("Parse").Invoke(null, new object[] {
                "# VAM Library import times v1\n作者.Scene.1\t1790827200000\nNew.Scene.1\t1790899200000\n" });
            if ((long)parsed["作者.Scene.1"] != 1790827200000L) throw new Exception("Import timestamp changed in game Mono");
            var compare = rules.GetMethod("CompareImported");
            if ((int)compare.Invoke(null, new object[] { 1790899200000L, 1790827200000L, "Z", "z", "1", "A", "a", "2" }) >= 0)
                throw new Exception("Newest software imports did not sort first");
            if ((int)compare.Invoke(null, new object[] { null, 1790827200000L, "A", "a", "1", "Z", "z", "2" }) <= 0)
                throw new Exception("Unindexed scenes did not sort last");
            string fixture = Path.Combine(Path.GetTempPath(), "MonoImportTimes-" + Guid.NewGuid().ToString("N") + ".tsv");
            try
            {
                File.WriteAllText(fixture, "# VAM Library import times v1\n作者.Scene.1\t1790827200000\n");
                var index = Activator.CreateInstance(indexType);
                indexType.GetMethod("Refresh").Invoke(index, new object[] { fixture, true });
                if ((long)indexType.GetMethod("Find").Invoke(index, new object[] { "作者.Scene.1" }) != 1790827200000L)
                    throw new Exception("Game Mono could not read the UTF-8 import-time snapshot");
            }
            finally { if (File.Exists(fixture)) File.Delete(fixture); }
            Console.WriteLine("PASS: software import-time parsing and sorting in game Mono");
            var metaType = assembly.GetType("VamLibrary.SceneBrowser.PackageMetaIndex", true);
            var metaIndex = Activator.CreateInstance(metaType);
            string missingMetaPath = Path.Combine(Path.GetTempPath(), "MonoMissingMeta-" + Guid.NewGuid().ToString("N") + ".tsv");
            metaType.GetMethod("Refresh").Invoke(metaIndex, new object[] { missingMetaPath, false });
            if ((bool)metaType.GetProperty("Available").GetValue(metaIndex, null))
                throw new Exception("Missing package-meta.tsv must gracefully degrade to unavailable");
            string metaFixture = Path.Combine(Path.GetTempPath(), "MonoPkgMeta-" + Guid.NewGuid().ToString("N") + ".tsv");
            try
            {
                File.WriteAllText(metaFixture, "# VAM Library package metadata v1\n作者.Scene.1\t收藏,舞蹈\t2\n", new System.Text.UTF8Encoding(false));
                metaType.GetMethod("Refresh").Invoke(metaIndex, new object[] { metaFixture, true });
                if (!(bool)metaType.GetProperty("Available").GetValue(metaIndex, null))
                    throw new Exception("Game Mono could not load package-meta.tsv");
                if (!(bool)metaType.GetMethod("HasTag").Invoke(metaIndex, new object[] { "作者.Scene.1", "收藏" }))
                    throw new Exception("Game Mono tag lookup failed");
                if ((int)metaType.GetMethod("MissingCount").Invoke(metaIndex, new object[] { "作者.Scene.1" }) != 2)
                    throw new Exception("Game Mono missing dependency count failed");
            }
            finally { if (File.Exists(metaFixture)) File.Delete(metaFixture); }
            Console.WriteLine("PASS: package-meta.tsv parsing, tag lookup, missing dependency count and graceful fallback in game Mono");
            // Exercise the actual Harmony sort callback with game types, without constructing Unity components.
            var gameAssembly = Assembly.LoadFrom(Path.Combine(root, "VaM_Data/Managed/Assembly-CSharp.dll"));
            var browserType = gameAssembly.GetType("uFileBrowser.FileBrowser", true);
            var itemType = browserType.GetNestedType("FileAndDirInfo", BindingFlags.Public | BindingFlags.NonPublic);
            var packageType = gameAssembly.GetType("MVR.FileManagement.VarPackage", true);
            var entryType = gameAssembly.GetType("MVR.FileManagement.VarFileEntry", true);
            Delegate.CreateDelegate(typeof(Action<>).MakeGenericType(browserType), plugin.GetField("SyncSort", BindingFlags.Static | BindingFlags.NonPublic).GetValue(null) as MethodInfo);
            Delegate.CreateDelegate(typeof(Action<,>).MakeGenericType(browserType, gameAssembly.GetType("uFileBrowser.FileButton", true)), plugin.GetField("HideButton", BindingFlags.Static | BindingFlags.NonPublic).GetValue(null) as MethodInfo);
            Console.WriteLine("PASS: open instance delegates bind private browser methods in game Mono");
            object browser = System.Runtime.Serialization.FormatterServices.GetUninitializedObject(browserType);
            object browserState = state.Invoke(null, new[] { browser });
            browserState.GetType().GetField("Scene").SetValue(browserState, true);
            var sizeItems = (System.Collections.IList)Activator.CreateInstance(typeof(System.Collections.Generic.List<>).MakeGenericType(itemType));
            sizeItems.Add(SizeItem(itemType, packageType, entryType, "Local", null, null));
            sizeItems.Add(SizeItem(itemType, packageType, entryType, "LargeZ", "Z", long.MaxValue));
            sizeItems.Add(SizeItem(itemType, packageType, entryType, "Empty", "B", 0));
            sizeItems.Add(SizeItem(itemType, packageType, entryType, "Medium", "A", 4294967296L));
            sizeItems.Add(SizeItem(itemType, packageType, entryType, "LargeA", "Z", long.MaxValue));
            var sortPatch = plugin.GetNestedType("SortPatch", BindingFlags.NonPublic).GetMethod("Postfix", BindingFlags.Static | BindingFlags.NonPublic);
            foreach (string mode in new[] { "SizeDescending", "SizeAscending" })
            {
                browserState.GetType().GetField("Mode").SetValue(browserState, plugin.GetField(mode, BindingFlags.Static | BindingFlags.NonPublic).GetRawConstantValue());
                sortPatch.Invoke(null, new[] { browser, sizeItems });
                string[] expected = mode == "SizeDescending"
                    ? new[] { "LargeA", "LargeZ", "Medium", "Empty", "Local" }
                    : new[] { "Empty", "Medium", "LargeA", "LargeZ", "Local" };
                for (int i = 0; i < expected.Length; i++)
                    if ((string)itemType.GetProperty("Name").GetValue(sizeItems[i], null) != expected[i])
                        throw new Exception("Package size sort callback failed: " + mode);
            }
            browserState.GetType().GetField("Scene").SetValue(browserState, false);
            browserState.GetType().GetField("Mode").SetValue(browserState, plugin.GetField("SizeDescending", BindingFlags.Static | BindingFlags.NonPublic).GetRawConstantValue());
            sortPatch.Invoke(null, new[] { browser, sizeItems });
            if ((string)itemType.GetProperty("Name").GetValue(sizeItems[0], null) != "Empty")
                throw new Exception("Package size sorting affected a non-scene browser");
            Console.WriteLine("PASS: real game sort callback uses 64-bit VAR sizes in both directions, keeps local scenes last and other browsers unchanged");
            string linkRoot = Environment.GetEnvironmentVariable("VAM_LINK_PROBE_ROOT");
            if (!String.IsNullOrEmpty(linkRoot))
            {
                // Cecil confirms FileManager.Refresh uses this exact call with AllDirectories.
                string[] discovered = Directory.GetFiles(linkRoot, "*.var", SearchOption.AllDirectories);
                if (discovered.Length != 1 || discovered[0].IndexOf("Linked") < 0) throw new Exception("Game Mono cannot discover VARs through directory junctions");
                var links = (System.Collections.IList)rules.GetMethod("ListFolders").Invoke(null, new object[] { linkRoot, "" });
                if (links.Count != 1) throw new Exception("Folder browser hid a valid directory junction");
                Console.WriteLine("PASS: game Mono discovers VARs through junctions and folder navigation exposes them");
            }
            var folders = (System.Collections.IList)rules.GetMethod("ListFolders").Invoke(null, new object[] { Path.Combine(root, "AddonPackages"), "" });
            if (folders.Count == 0) throw new Exception("Expected folders in the regression game library");
            var createItem = plugin.GetMethod("CreateNavigationItem", BindingFlags.Static | BindingFlags.NonPublic);
            foreach (object folder in folders)
            {
                string relative = (string)folder.GetType().GetField("RelativePath").GetValue(folder);
                object item = createItem.Invoke(null, new object[] { Path.Combine(root, "AddonPackages/" + relative) });
                var type = item.GetType();
                if (!(bool)type.GetProperty("isDirectory").GetValue(item, null)) throw new Exception("Not a native grid directory item");
                if (type.GetProperty("DirectoryEntry").GetValue(item, null) != null || type.GetProperty("FileEntry").GetValue(item, null) != null)
                    throw new Exception("Navigation would be hidden by native search filtering");
            }
            Console.WriteLine("PASS: " + folders.Count + " real AddonPackages folders become native grid navigation entries without a sidebar");
            return 0;
        }
        catch (Exception e)
        {
            Console.WriteLine(e);
            var load = e as ReflectionTypeLoadException;
            if (load != null) foreach (var inner in load.LoaderExceptions) Console.WriteLine(inner);
            return 1;
        }
    }

    static object SizeItem(Type itemType, Type packageType, Type entryType, string name, string author, long? size)
    {
        object item = System.Runtime.Serialization.FormatterServices.GetUninitializedObject(itemType);
        SetProperty(item, "Name", name);
        SetProperty(item, "FullName", name + ".json");
        if (size.HasValue)
        {
            object package = System.Runtime.Serialization.FormatterServices.GetUninitializedObject(packageType);
            SetProperty(package, "Size", size.Value);
            SetProperty(package, "Creator", author);
            object entry = System.Runtime.Serialization.FormatterServices.GetUninitializedObject(entryType);
            SetProperty(entry, "Package", package);
            SetProperty(item, "FileEntry", entry);
        }
        return item;
    }

    static void SetProperty(object target, string name, object value)
    {
        target.GetType().GetProperty(name).GetSetMethod(true).Invoke(target, new[] { value });
    }
}
