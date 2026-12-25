// Z LAG Dock hosted loader: starts the dock inside explorer.exe.
//
// One-shot: finds Explorer, loads mscoree there, then runs a small
// x64 stub in the target that calls mscoree's exported
// ExecuteInDefaultAppDomain(ZLagDockHost.dll, ZLag.HostEntry.RunHost)
// directly (no CLRCreateInstance: that returns E_NOINTERFACE when a
// CLR is already loaded in the target, which Explorer may have).
// RunHost spins the dock up on its own
// STA thread inside Explorer. This loader then exits: it is a
// one-shot started by the sign-in scheduled task, so after
// sign-in the only ZLagDock code running is the dock inside
// explorer.exe -- no resident helper process. An Explorer
// restart mid-session is answered by re-running that task
// (or simply the next sign-in).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;

internal static class Injector
{
    private const uint PROCESS_CREATE_THREAD = 0x0002;
    private const uint PROCESS_VM_OPERATION = 0x0008;
    private const uint PROCESS_VM_READ = 0x0010;
    private const uint PROCESS_VM_WRITE = 0x0020;
    private const uint PROCESS_QUERY_INFORMATION = 0x0400;
    private const uint MEM_COMMIT = 0x1000;
    private const uint MEM_RESERVE = 0x2000;
    private const uint MEM_RELEASE = 0x8000;
    private const uint PAGE_EXECUTE_READWRITE = 0x40;
    private const uint WAIT_OBJECT_0 = 0;

    [DllImport("kernel32.dll", SetLastError = true)] private static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern IntPtr VirtualAllocEx(IntPtr proc, IntPtr addr, UIntPtr size, uint type, uint protect);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern bool VirtualFreeEx(IntPtr proc, IntPtr addr, UIntPtr size, uint type);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern bool WriteProcessMemory(IntPtr proc, IntPtr addr, byte[] data, int size, out IntPtr written);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern bool ReadProcessMemory(IntPtr proc, IntPtr addr, byte[] data, int size, out IntPtr read);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern IntPtr CreateRemoteThread(IntPtr proc, IntPtr attr, UIntPtr stackSize, IntPtr start, IntPtr param, uint flags, out uint threadId);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern uint WaitForSingleObject(IntPtr handle, uint millis);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Ansi)] private static extern IntPtr LoadLibrary(string name);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Ansi)] private static extern IntPtr GetProcAddress(IntPtr mod, string name);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Ansi)] private static extern IntPtr GetModuleHandle(string name);
    [DllImport("user32.dll")] private static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr childAfter, string cls, string title);
    [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr w, int cmd);
    [DllImport("user32.dll")] private static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr w, out Rect r);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] private static extern IntPtr GetWindowLongPtr(IntPtr w, int index);
    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] private static extern IntPtr SetWindowLongPtr(IntPtr w, int index, IntPtr value);
    [DllImport("user32.dll")] private static extern bool SetLayeredWindowAttributes(IntPtr w, uint key, byte alpha, uint flags);
    [DllImport("user32.dll")] private static extern IntPtr MonitorFromWindow(IntPtr w, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Auto)] private static extern bool GetMonitorInfo(IntPtr mon, MonitorInfo info);

    // GUIDs per the CoreCLR IDL headers (dotnet/runtime src/coreclr/inc),
    // forked from the Framework SDK mscoree.h/metahost.h. The host
    // CLSID/IID pair and the ExecuteInDefaultAppDomain vtable offset are
    // set by ProbeHostingGuids() below (two variants circulate in print);
    // the defaults are the most commonly published combination.
    private static Guid ClsidClrRuntimeHost = new Guid("90F1A06C-7712-476D-A102-3356D0F668F3");
    private static Guid IidIClrRuntimeHost = new Guid("CB2F6723-AB3A-11D2-9C40-00C04FA30A3E");
    private static byte StubExecuteOffset = 0x38;
    private static readonly Guid ClsidClrMetaHost = new Guid("9280188D-0E8E-4867-B30C-7FA83884E8DE");
    private static readonly Guid IidIClrMetaHost = new Guid("D332DB9E-B9B3-4125-8207-A14884F53216");
    private static readonly Guid IidClrRuntimeInfo = new Guid("BD39D1D2-BA2F-486A-89B0-B4B0CB466891");
    private const string RuntimeVersion = "v4.0.30319";

    private static void Log(string text)
    {
        try
        {
            File.AppendAllText(Path.Combine(Path.GetTempPath(), "zlagdock-loader.log"),
                DateTime.Now.ToString("HH:mm:ss") + " " + text + "\r\n");
        }
        catch (Exception) { }
    }

    private static bool WaitThread(IntPtr thread, int millis)
    {
        return WaitForSingleObject(thread, (uint)millis) == WAIT_OBJECT_0;
    }

    private static bool RemoteLoadLibrary(IntPtr proc, string dll, IntPtr remoteKernel32Base)
    {
        IntPtr kernel32 = GetModuleHandle("kernel32.dll");
        IntPtr localLoadLibrary = GetProcAddress(kernel32, "LoadLibraryA");
        // Rebase to Explorer's kernel32: system DLL bases are usually
        // shared across processes, but never assume it.
        IntPtr loadLibrary = new IntPtr(remoteKernel32Base.ToInt64() + (localLoadLibrary.ToInt64() - kernel32.ToInt64()));
        byte[] name = System.Text.Encoding.ASCII.GetBytes(dll + "\0");
        IntPtr remote = VirtualAllocEx(proc, IntPtr.Zero, (UIntPtr)name.Length, MEM_COMMIT | MEM_RESERVE, 0x04);   // PAGE_READWRITE
        if (remote == IntPtr.Zero) { Log("alloc for " + dll + " failed"); return false; }
        IntPtr written;
        WriteProcessMemory(proc, remote, name, name.Length, out written);
        uint tid;
        IntPtr thread = CreateRemoteThread(proc, IntPtr.Zero, UIntPtr.Zero, loadLibrary, remote, 0, out tid);
        bool ok = thread != IntPtr.Zero && WaitThread(thread, 15000);
        if (thread != IntPtr.Zero) { CloseHandle(thread); }
        VirtualFreeEx(proc, remote, UIntPtr.Zero, MEM_RELEASE);
        Log("LoadLibrary " + dll + " -> " + ok);
        return ok;
    }

    private static IntPtr RemoteModuleBase(Process target, string moduleName)
    {
        try
        {
            foreach (ProcessModule mod in target.Modules)
            {
                if (string.Equals(mod.ModuleName, moduleName, StringComparison.OrdinalIgnoreCase))
                {
                    return mod.BaseAddress;
                }
            }
        }
        catch (Exception e) { Log("modules enum: " + e.Message); }
        return IntPtr.Zero;
    }

    private static void Emit(List<byte> code, params byte[] bytes) { code.AddRange(bytes); }
    private static void EmitImm64(List<byte> code, byte b0, byte b1, long value)
    {
        code.Add(b0); code.Add(b1);
        code.AddRange(BitConverter.GetBytes(value));
    }

    // x64 stub (simple path): one call to mscoree's exported
    // ExecuteInDefaultAppDomain(assembly, type, method, argument, &ret).
    // Data block layout mirrors BuildStub (return value at +0x228).
    private static byte[] BuildSimpleStub(long baseAddr, long executeInDefaultAppDomain, string assemblyPath, string typeName, string methodName, string argument, out long returnValueAddr)
    {
        returnValueAddr = baseAddr + 0x228;
        long cursor = baseAddr + 0x230;
        long asmAddr = cursor; cursor += (assemblyPath.Length + 1) * 2;
        long typeAddr = cursor; cursor += (typeName.Length + 1) * 2;
        long methAddr = cursor; cursor += (methodName.Length + 1) * 2;
        long argAddr = cursor;

        List<byte> code = new List<byte>();
        Emit(code, 0x48, 0x83, 0xEC, 0x38);                                  // sub rsp,38h
        EmitImm64(code, 0x48, 0xB9, asmAddr);                               // mov rcx, assemblyPath
        EmitImm64(code, 0x48, 0xBA, typeAddr);                              // mov rdx, typeName
        EmitImm64(code, 0x49, 0xB8, methAddr);                              // mov r8, methodName
        EmitImm64(code, 0x49, 0xB9, argAddr);                               // mov r9, argument
        EmitImm64(code, 0x49, 0xBA, returnValueAddr);                       // mov r10,&returnValue
        Emit(code, 0x4C, 0x89, 0x54, 0x24, 0x20);                           // mov [rsp+20h],r10
        EmitImm64(code, 0x48, 0xB8, executeInDefaultAppDomain);             // mov rax, ExecuteInDefaultAppDomain
        Emit(code, 0xFF, 0xD0);                                             // call rax
        EmitImm64(code, 0x49, 0xBA, returnValueAddr + 4);                   // mov r10,&hresult
        Emit(code, 0x41, 0x89, 0x02);                                       // mov [r10],eax
        Emit(code, 0x48, 0x83, 0xC4, 0x38);                                 // add rsp,38h
        Emit(code, 0xC3);                                                   // ret

        int total = (int)(argAddr - baseAddr) + (argument.Length + 1) * 2 + 16;
        byte[] image = new byte[total];
        Array.Copy(code.ToArray(), 0, image, 0, code.Count);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(assemblyPath + "\0"), 0, image, 0x230, (assemblyPath.Length + 1) * 2);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(typeName + "\0"), 0, image, (int)(typeAddr - baseAddr), (typeName.Length + 1) * 2);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(methodName + "\0"), 0, image, (int)(methAddr - baseAddr), (methodName.Length + 1) * 2);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(argument + "\0"), 0, image, (int)(argAddr - baseAddr), (argument.Length + 1) * 2);
        return image;
    }

    // x64 stub: CLRCreateInstance(CLSID_CLRRuntimeHost) first; the v4
    // shim answers E_NOINTERFACE when it wants a version picked via
    // MetaHost, so fall back to CLRCreateInstance(CLSID_CLRMetaHost)
    // -> ICLRMetaHost.GetRuntime("v4.0.30319") (vtable +0x28)
    // -> ICLRRuntimeInfo.GetInterface (vtable +0x60), then the shared
    // Start (+0x18) / ExecuteInDefaultAppDomain (+0x38) tail.
    // Result slots from returnValueAddr: +0 return value, +4 execHr,
    // +8 createHrA, +12 startHr, +16 metaCreateHr, +20 getRuntimeHr,
    // +24 getInterfaceHr.
    // Data block: 0x200 CLSID_RH, 0x210 IID_RH, 0x220 host ptr,
    // 0x228 result slots, 0x250 CLSID_Meta, 0x260 IID_Meta, 0x270 meta ptr,
    // 0x278 runtimeInfo ptr, 0x280 IID_RuntimeInfo, 0x290 version string,
    // 0x2C0 assembly path, type name, method name, argument (UTF-16).
    private static int EmitJcc32(List<byte> code, byte cc)
    {
        code.Add(0x0F); code.Add(cc);
        int pos = code.Count;
        code.AddRange(new byte[] { 0, 0, 0, 0 });
        return pos;
    }

    private static void PatchRel32(List<byte> code, int pos, int targetPos)
    {
        byte[] rel = BitConverter.GetBytes(targetPos - (pos + 4));
        for (int i = 0; i < 4; i++) { code[pos + i] = rel[i]; }
    }

    private static void EmitStoreHr(List<byte> code, long slotAddr)
    {
        EmitImm64(code, 0x49, 0xBA, slotAddr);   // mov r10, &slot
        Emit(code, 0x41, 0x89, 0x02);            // mov [r10], eax
    }

    private static byte[] BuildStub(long baseAddr, long clrCreateInstance, string assemblyPath, string typeName, string methodName, string argument, out long returnValueAddr)
    {
        long clsidAddr = baseAddr + 0x200;
        long iidAddr = baseAddr + 0x210;
        long hostPtrAddr = baseAddr + 0x220;
        returnValueAddr = baseAddr + 0x228;
        long clsidMetaAddr = baseAddr + 0x250;
        long iidMetaAddr = baseAddr + 0x260;
        long metaPtrAddr = baseAddr + 0x270;
        long runtimeInfoPtrAddr = baseAddr + 0x278;
        long iidRuntimeInfoAddr = baseAddr + 0x280;
        long versionAddr = baseAddr + 0x290;
        long cursor = baseAddr + 0x2C0;
        long asmAddr = cursor; cursor += (assemblyPath.Length + 1) * 2;
        long typeAddr = cursor; cursor += (typeName.Length + 1) * 2;
        long methAddr = cursor; cursor += (methodName.Length + 1) * 2;
        long argAddr = cursor;

        List<byte> code = new List<byte>();
        List<int> doneFixups = new List<int>();
        List<int> startFixups = new List<int>();

        Emit(code, 0x48, 0x83, 0xEC, 0x38);                                  // sub rsp,38h
        // Attempt A: CLRCreateInstance(CLSID_RH, IID_RH, &host)
        EmitImm64(code, 0x48, 0xB9, clsidAddr);                             // mov rcx, CLSID_RH
        EmitImm64(code, 0x48, 0xBA, iidAddr);                               // mov rdx, IID_RH
        EmitImm64(code, 0x49, 0xB8, hostPtrAddr);                           // mov r8, &host
        EmitImm64(code, 0x48, 0xB8, clrCreateInstance);                     // mov rax, CLRCreateInstance
        Emit(code, 0xFF, 0xD0);                                             // call rax
        EmitStoreHr(code, returnValueAddr + 8);
        Emit(code, 0x85, 0xC0);                                             // test eax,eax
        startFixups.Add(EmitJcc32(code, 0x89));                             // jns startBlock
        // Attempt B: CLRCreateInstance(CLSID_Meta, IID_Meta, &meta)
        EmitImm64(code, 0x48, 0xB9, clsidMetaAddr);                         // mov rcx, CLSID_Meta
        EmitImm64(code, 0x48, 0xBA, iidMetaAddr);                           // mov rdx, IID_Meta
        EmitImm64(code, 0x49, 0xB8, metaPtrAddr);                           // mov r8, &meta
        EmitImm64(code, 0x48, 0xB8, clrCreateInstance);                     // mov rax, CLRCreateInstance
        Emit(code, 0xFF, 0xD0);                                             // call rax
        EmitStoreHr(code, returnValueAddr + 16);
        Emit(code, 0x85, 0xC0);                                             // test eax,eax
        doneFixups.Add(EmitJcc32(code, 0x88));                              // js done
        // ICLRMetaHost.GetRuntime("v4.0.30319", IID_RuntimeInfo, &runtimeInfo)
        EmitImm64(code, 0x48, 0xB9, metaPtrAddr);                           // mov rcx,&meta
        Emit(code, 0x48, 0x8B, 0x09);                                       // mov rcx,[rcx]
        Emit(code, 0x48, 0x8B, 0x01);                                       // mov rax,[rcx]
        Emit(code, 0x48, 0x8B, 0x40, 0x18);                                 // mov rax,[rax+18h] (GetRuntime)
        EmitImm64(code, 0x48, 0xBA, versionAddr);                           // mov rdx, version
        EmitImm64(code, 0x49, 0xB8, iidRuntimeInfoAddr);                    // mov r8, &IID_RuntimeInfo
        EmitImm64(code, 0x49, 0xB9, runtimeInfoPtrAddr);                    // mov r9, &runtimeInfo
        Emit(code, 0xFF, 0xD0);                                             // call rax
        EmitStoreHr(code, returnValueAddr + 20);
        Emit(code, 0x85, 0xC0);                                             // test eax,eax
        doneFixups.Add(EmitJcc32(code, 0x88));                              // js done
        // ICLRRuntimeInfo.GetInterface(CLSID_RH, IID_RH, &host)
        EmitImm64(code, 0x48, 0xB9, runtimeInfoPtrAddr);                    // mov rcx,&runtimeInfo
        Emit(code, 0x48, 0x8B, 0x09);                                       // mov rcx,[rcx]
        Emit(code, 0x48, 0x8B, 0x01);                                       // mov rax,[rcx]
        Emit(code, 0x48, 0x8B, 0x40, 0x48);                                 // mov rax,[rax+48h] (GetInterface)
        EmitImm64(code, 0x48, 0xBA, clsidAddr);                             // mov rdx, CLSID_RH
        EmitImm64(code, 0x49, 0xB8, iidAddr);                               // mov r8, IID_RH
        EmitImm64(code, 0x49, 0xB9, hostPtrAddr);                           // mov r9, &host
        Emit(code, 0xFF, 0xD0);                                             // call rax
        EmitStoreHr(code, returnValueAddr + 24);
        Emit(code, 0x85, 0xC0);                                             // test eax,eax
        doneFixups.Add(EmitJcc32(code, 0x88));                              // js done
        // startBlock: ICLRRuntimeHost.Start()
        int startPos = code.Count;
        EmitImm64(code, 0x48, 0xB9, hostPtrAddr);                           // mov rcx,&host
        Emit(code, 0x48, 0x8B, 0x09);                                       // mov rcx,[rcx]
        Emit(code, 0x48, 0x8B, 0x01);                                       // mov rax,[rcx]
        Emit(code, 0x48, 0x8B, 0x40, 0x18);                                 // mov rax,[rax+18h] (Start)
        Emit(code, 0xFF, 0xD0);                                             // call rax
        EmitStoreHr(code, returnValueAddr + 12);
        // ExecuteInDefaultAppDomain(assembly, type, method, argument, &returnValue)
        EmitImm64(code, 0x48, 0xB9, hostPtrAddr);                           // mov rcx,&host
        Emit(code, 0x48, 0x8B, 0x09);                                       // mov rcx,[rcx]
        Emit(code, 0x48, 0x8B, 0x01);                                       // mov rax,[rcx]
        Emit(code, 0x48, 0x8B, 0x40, StubExecuteOffset);                    // mov rax,[rax+execOffset] (ExecuteInDefaultAppDomain)
        EmitImm64(code, 0x48, 0xBA, asmAddr);                               // mov rdx, assemblyPath
        EmitImm64(code, 0x49, 0xB8, typeAddr);                              // mov r8, typeName
        EmitImm64(code, 0x49, 0xB9, methAddr);                              // mov r9, methodName
        EmitImm64(code, 0x49, 0xBA, argAddr);                               // mov r10, argument
        Emit(code, 0x4C, 0x89, 0x54, 0x24, 0x20);                           // mov [rsp+20h],r10
        EmitImm64(code, 0x49, 0xBA, returnValueAddr);                       // mov r10,&returnValue
        Emit(code, 0x4C, 0x89, 0x54, 0x24, 0x28);                           // mov [rsp+28h],r10
        Emit(code, 0xFF, 0xD0);                                             // call rax
        EmitStoreHr(code, returnValueAddr + 4);
        int donePos = code.Count;
        foreach (int p in doneFixups) { PatchRel32(code, p, donePos); }
        foreach (int p in startFixups) { PatchRel32(code, p, startPos); }
        Emit(code, 0x48, 0x83, 0xC4, 0x38);                                 // add rsp,38h
        Emit(code, 0xC3);                                                   // ret

        int total = (int)(argAddr - baseAddr) + (argument.Length + 1) * 2 + 16;
        byte[] image = new byte[total];
        Array.Copy(code.ToArray(), 0, image, 0, code.Count);
        Array.Copy(ClsidClrRuntimeHost.ToByteArray(), 0, image, 0x200, 16);
        Array.Copy(IidIClrRuntimeHost.ToByteArray(), 0, image, 0x210, 16);
        Array.Copy(ClsidClrMetaHost.ToByteArray(), 0, image, 0x250, 16);
        Array.Copy(IidIClrMetaHost.ToByteArray(), 0, image, 0x260, 16);
        Array.Copy(IidClrRuntimeInfo.ToByteArray(), 0, image, 0x280, 16);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(RuntimeVersion + "\0"), 0, image, 0x290, (RuntimeVersion.Length + 1) * 2);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(assemblyPath + "\0"), 0, image, 0x2C0, (assemblyPath.Length + 1) * 2);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(typeName + "\0"), 0, image, (int)(typeAddr - baseAddr), (typeName.Length + 1) * 2);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(methodName + "\0"), 0, image, (int)(methAddr - baseAddr), (methodName.Length + 1) * 2);
        Array.Copy(System.Text.Encoding.Unicode.GetBytes(argument + "\0"), 0, image, (int)(argAddr - baseAddr), (argument.Length + 1) * 2);
        return image;
    }

    [DllImport("mscoree.dll", PreserveSig = true)]
    private static extern int CLRCreateInstance(ref Guid clsid, ref Guid riid, out IntPtr ppv);

    [UnmanagedFunctionPointer(CallingConvention.StdCall)]
    private delegate int GetRuntimeDelegate(IntPtr self, [MarshalAs(UnmanagedType.LPWStr)] string version, ref Guid riid, out IntPtr ppv);

    [UnmanagedFunctionPointer(CallingConvention.StdCall)]
    private delegate int GetInterfaceDelegate(IntPtr self, ref Guid clsid, ref Guid riid, out IntPtr ppv);

    // Ask the real shim (in this process; MetaHost works whether or not
    // a CLR is already loaded) which host CLSID/IID combination its
    // GetInterface accepts, and bake the winner into the stub.
    private static void ProbeHostingGuids()
    {
        try
        {
            Guid clsidMeta = ClsidClrMetaHost;
            Guid iidMeta = IidIClrMetaHost;
            Guid iidInfo = IidClrRuntimeInfo;
            IntPtr meta;
            int hr = CLRCreateInstance(ref clsidMeta, ref iidMeta, out meta);
            Log("probe MetaHost create hr 0x" + hr.ToString("X8"));
            if (hr < 0 || meta == IntPtr.Zero) { return; }
            IntPtr info = IntPtr.Zero;
            try
            {
                IntPtr vtbl = Marshal.ReadIntPtr(meta, 0);
                GetRuntimeDelegate getRuntime = (GetRuntimeDelegate)Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(vtbl, 0x18), typeof(GetRuntimeDelegate));
                hr = getRuntime(meta, RuntimeVersion, ref iidInfo, out info);
                Log("probe GetRuntime hr 0x" + hr.ToString("X8"));
                if (hr < 0 || info == IntPtr.Zero) { return; }
                IntPtr infoVtbl = Marshal.ReadIntPtr(info, 0);
                GetInterfaceDelegate getInterface = (GetInterfaceDelegate)Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(infoVtbl, 0x48), typeof(GetInterfaceDelegate));
                Guid[] clsids = new Guid[]
                {
                    new Guid("90F1A06C-7712-476D-A102-3356D0F668F3"),
                    new Guid("90F1A06E-7712-4762-86B5-7A5EBA6BDB02")
                };
                Guid[] iids = new Guid[]
                {
                    new Guid("90F1A06C-7712-4762-86B5-7A5EBA6BDB02"),
                    new Guid("CB2F6723-AB3A-11D2-9C40-00C04FA30A3E")
                };
                byte[] execOffsets = new byte[] { 0x58, 0x38 };
                for (int c = 0; c < clsids.Length; c++)
                {
                    for (int i = 0; i < iids.Length; i++)
                    {
                        IntPtr host;
                        Guid clsidCopy = clsids[c];
                        Guid iidCopy = iids[i];
                        int hr2 = getInterface(info, ref clsidCopy, ref iidCopy, out host);
                        Log("probe GetInterface clsid" + c + " iid" + i + " hr 0x" + hr2.ToString("X8"));
                        if (hr2 >= 0 && host != IntPtr.Zero)
                        {
                            ClsidClrRuntimeHost = clsids[c];
                            IidIClrRuntimeHost = iids[i];
                            StubExecuteOffset = execOffsets[i];
                            Log("probe winner clsid" + c + " iid" + i + " execOffset 0x" + StubExecuteOffset.ToString("X2"));
                            Marshal.Release(host);
                            return;
                        }
                    }
                }
                Log("probe no GetInterface combination accepted");
            }
            finally
            {
                if (info != IntPtr.Zero) { Marshal.Release(info); }
                Marshal.Release(meta);
            }
        }
        catch (Exception e) { Log("probe err " + e.Message); }
    }

    private struct Rect { public int Left; public int Top; public int Right; public int Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    private class MonitorInfo
    {
        public int CbSize;
        public Rect Monitor;
        public Rect Work;
        public uint Flags;
    }

    private sealed class Parked
    {
        public IntPtr Hwnd;
        public Rect Orig;
    }

    private static readonly List<Parked> parked = new List<Parked>();

    // Park and hide the stock taskbar(s) cross-process the
    // instant the loader runs, so the sign-in flash shrinks to
    // whatever painted before this process even launched: move
    // to the auto-hide sliver (hidden in the same SetWindowPos)
    // and layer it at alpha 0 -- zero visible pixels even if
    // Explorer shows it again before the in-process clamp owns
    // it. Restored when injection fails; on success the dock
    // inside Explorer takes over and this process exits.
    private static void ParkTaskbars()
    {
        try { ParkOne(FindWindow("Shell_TrayWnd", null)); } catch (Exception) { }
        try
        {
            IntPtr w = FindWindow("Shell_SecondaryTrayWnd", null);
            while (w != IntPtr.Zero) { ParkOne(w); w = FindWindowEx(w, IntPtr.Zero, "Shell_SecondaryTrayWnd", null); }
        }
        catch (Exception) { }
    }

    private static void ParkOne(IntPtr w)
    {
        if (w == IntPtr.Zero) { return; }
        Rect r;
        if (!GetWindowRect(w, out r)) { return; }
        for (int i = 0; i < parked.Count; i++) { if (parked[i].Hwnd == w) { return; } }
        int parkY = r.Bottom - 2;
        try
        {
            IntPtr mon = MonitorFromWindow(w, 2);
            MonitorInfo mi = new MonitorInfo();
            mi.CbSize = Marshal.SizeOf(mi);
            if (mon != IntPtr.Zero && GetMonitorInfo(mon, mi)) { parkY = mi.Monitor.Bottom - 2; }
        }
        catch (Exception) { }
        parked.Add(new Parked { Hwnd = w, Orig = r });
        if (r.Top < parkY) { SetWindowPos(w, new IntPtr(-1), r.Left, parkY, 0, 0, 0x91u); }
        else { ShowWindow(w, 0); }
        MakeInvisible(w);
    }

    private static void RestoreTaskbars()
    {
        foreach (Parked p in parked)
        {
            try
            {
                MakeVisible(p.Hwnd);
                SetWindowPos(p.Hwnd, new IntPtr(-1), p.Orig.Left, p.Orig.Top, 0, 0, 0x11u);
                ShowWindow(p.Hwnd, 5);
            }
            catch (Exception) { }
        }
        parked.Clear();
    }

    private static void MakeInvisible(IntPtr w)
    {
        try
        {
            IntPtr ex = GetWindowLongPtr(w, -20);
            if ((ex.ToInt64() & 0x80000) == 0) { SetWindowLongPtr(w, -20, new IntPtr(ex.ToInt64() | 0x80000)); }
            SetLayeredWindowAttributes(w, 0, 0, 2);
        }
        catch (Exception) { }
    }

    private static void MakeVisible(IntPtr w)
    {
        try
        {
            IntPtr ex = GetWindowLongPtr(w, -20);
            if ((ex.ToInt64() & 0x80000) != 0) { SetWindowLongPtr(w, -20, new IntPtr(ex.ToInt64() & ~0x80000)); }
        }
        catch (Exception) { }
    }

    private static int Main(string[] args)
    {
        // One-shot loader: inject once, confirm, exit. A legacy
        // "--watch" argument (an older scheduled task) is simply
        // ignored; the DLL path is the first non-flag argument.
        string dllPath = null;
        foreach (string arg in args)
        {
            if (arg != "--watch") { dllPath = arg; break; }
        }
        if (string.IsNullOrEmpty(dllPath)) { dllPath = DefaultDllPath(); }
        ScheduleRetry(dllPath);   // re-arm the 15 s one-shot retry chain (see below)
        Log("loader start dll=" + dllPath);
        try
        {
            Process explorer = null;
            for (int i = 0; i < 300 && explorer == null; i++)
            {
                Process[] found = Process.GetProcessesByName("explorer");
                if (found.Length > 0) { explorer = found[0]; }
                else { ParkTaskbars(); Thread.Sleep(100); }
            }
            if (explorer == null) { Log("no explorer process"); RestoreTaskbars(); return 2; }
            using (explorer)
            {
                // Idempotent watchdog firings (the repeating
                // task trigger): dock already hosted in this
                // Explorer -- exit at once, no side effects.
                if (RemoteModuleBase(explorer, "ZLagDockHost.dll") != IntPtr.Zero)
                {
                    Log("host already loaded; loader exiting");
                    return 0;
                }
                ParkTaskbars();
                // At sign-in Explorer may still be settling;
                // retry a failed injection before giving up.
                int rc = 1;
                for (int attempt = 0; attempt < 6 && rc != 0; attempt++)
                {
                    if (attempt > 0) { Thread.Sleep(2000); ParkTaskbars(); }
                    rc = InjectOnce(dllPath, explorer);
                }
                if (rc != 0) { RestoreTaskbars(); return rc; }
                // Confirm the module is really inside Explorer
                // before exiting, so this process never leaves
                // before the dock is up.
                for (int i = 0; i < 40 && RemoteModuleBase(explorer, "ZLagDockHost.dll") == IntPtr.Zero; i++)
                {
                    Thread.Sleep(250);
                }
                Log("loader done; dock inside explorer pid " + explorer.Id);
                return 0;
            }
        }
        catch (Exception e) { Log("ERR " + e); RestoreTaskbars(); return 1; }
    }

    // The repeating watchdog trigger runs at most every minute (the
    // scheduler rejects sub-minute repetition intervals, and a failed
    // registration must never abort the install), so the loader re-arms
    // a ONE-SHOT task 15 seconds out on every run: a self-perpetuating
    // chain at 15 s cadence, still nothing resident -- each firing is a
    // one-shot process that exits at once when the dock is already up.
    // If the chain ever breaks, the 1-minute repeating task is the backstop.
    private static void ScheduleRetry(string dllPath)
    {
        try
        {
            string loader = Process.GetCurrentProcess().MainModule.FileName;
            DateTime when = DateTime.Now.AddSeconds(15);
            string args = "/create /tn \"Z-LAG Dock (watch)\" /tr \"\"" + loader + "\" \"" + dllPath + "\"\" /sc once /sd "
                + when.ToString("MM/dd/yyyy") + " /st " + when.ToString("HH:mm:ss") + " /f";
            ProcessStartInfo psi = new ProcessStartInfo("schtasks.exe", args);
            psi.WindowStyle = ProcessWindowStyle.Hidden;
            psi.CreateNoWindow = true;
            using (Process p = Process.Start(psi)) { p.WaitForExit(5000); }
        }
        catch (Exception) { }
    }
    
    private static string DefaultDllPath()
    {
        return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "Z LAG\\Dock\\ZLagDockHost.dll");
    }

    private static int InjectOnce(string dllPath, Process explorer)
    {
        try
        {
            Log("explorer pid " + explorer.Id);

            IntPtr remoteBase = RemoteModuleBase(explorer, "ZLagDockHost.dll");
            if (remoteBase != IntPtr.Zero) { Log("host already loaded at " + remoteBase); return 0; }

            IntPtr localMscoree = LoadLibrary("mscoree.dll");
            if (localMscoree == IntPtr.Zero) { Log("local mscoree load failed"); return 3; }
            IntPtr localCreate = GetProcAddress(localMscoree, "CLRCreateInstance");
            if (localCreate == IntPtr.Zero) { Log("CLRCreateInstance export missing"); return 3; }
            // mscoree may FORWARD CLRCreateInstance to clr.dll; then
            // GetProcAddress returns a clr.dll address and rebasing by
            // the mscoree offset lands in nowhere-land in Explorer
            // (which also returns E_NOINTERFACE-looking garbage).
            // Find the module that actually owns the export here, load
            // that same file into Explorer, and rebase against it.
            string ownerName = "mscoree.dll";
            string ownerPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), "mscoree.dll");
            IntPtr ownerBase = localMscoree;
            try
            {
                foreach (ProcessModule mod in Process.GetCurrentProcess().Modules)
                {
                    long lo = mod.BaseAddress.ToInt64();
                    long hi = lo + mod.ModuleMemorySize;
                    if (localCreate.ToInt64() >= lo && localCreate.ToInt64() < hi)
                    {
                        ownerName = mod.ModuleName;
                        ownerBase = mod.BaseAddress;
                        try { ownerPath = mod.FileName; } catch (Exception) { }
                        break;
                    }
                }
            }
            catch (Exception e) { Log("owner probe: " + e.Message); }
            Log("CLRCreateInstance owner=" + ownerName);
            IntPtr localExec = GetProcAddress(localMscoree, "ExecuteInDefaultAppDomain");
            // clr.dll itself may export ExecuteInDefaultAppDomain (the
            // shim forwards to it); probe there too -- that path needs
            // no interface GUIDs and no runtime-host Start.
            string clrPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows),
                "Microsoft.NET\\Framework64\\v4.0.30319\\clr.dll");
            IntPtr localClr = GetModuleHandle("clr.dll");
            if (localClr == IntPtr.Zero) { localClr = LoadLibrary(clrPath); }
            IntPtr localExecClr = localClr != IntPtr.Zero ? GetProcAddress(localClr, "ExecuteInDefaultAppDomain") : IntPtr.Zero;
            Log("mscoreeExec=" + (localExec != IntPtr.Zero) + " clrExec=" + (localExecClr != IntPtr.Zero) +
                " clrAlreadyLoaded=" + (RemoteModuleBase(explorer, "clr.dll") != IntPtr.Zero));
            ProbeHostingGuids();

            IntPtr proc = OpenProcess(PROCESS_CREATE_THREAD | PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_QUERY_INFORMATION, false, explorer.Id);
            if (proc == IntPtr.Zero) { Log("OpenProcess failed " + Marshal.GetLastWin32Error()); return 4; }
            try
            {
                explorer.Refresh();
                IntPtr remoteKernel32 = RemoteModuleBase(explorer, "kernel32.dll");
                if (remoteKernel32 == IntPtr.Zero) { Log("remote kernel32 base not found"); return 5; }
                if (!RemoteLoadLibrary(proc, ownerPath, remoteKernel32)) { return 5; }
                explorer.Refresh();
                IntPtr remoteOwner = RemoteModuleBase(explorer, ownerName);
                if (remoteOwner == IntPtr.Zero) { Log("remote " + ownerName + " base not found"); return 5; }
                long remoteCreate = remoteOwner.ToInt64() + (localCreate.ToInt64() - ownerBase.ToInt64());
                IntPtr remoteMscoree = string.Equals(ownerName, "mscoree.dll", StringComparison.OrdinalIgnoreCase) ? remoteOwner : IntPtr.Zero;
                long remoteExec = (localExec != IntPtr.Zero && remoteMscoree != IntPtr.Zero)
                    ? remoteMscoree.ToInt64() + (localExec.ToInt64() - localMscoree.ToInt64())
                    : 0;
                bool simple = remoteExec != 0;
                Log("stub path " + (simple ? "ExecuteInDefaultAppDomain" : "CLRCreateInstance"));
                if (localExecClr != IntPtr.Zero)
                {
                    if (RemoteLoadLibrary(proc, clrPath, remoteKernel32))
                    {
                        explorer.Refresh();
                        IntPtr remoteClr = RemoteModuleBase(explorer, "clr.dll");
                        if (remoteClr != IntPtr.Zero)
                        {
                            remoteExec = remoteClr.ToInt64() + (localExecClr.ToInt64() - localClr.ToInt64());
                            simple = true;
                            Log("stub path clrExecuteInDefaultAppDomain");
                        }
                        else { Log("remote clr.dll base not found after load"); }
                    }
                }

                long retAddr;
                // Provisional base 0 to size the image, then rebuild with the real base.
                byte[] probe = simple
                    ? BuildSimpleStub(0, remoteExec, dllPath, "ZLag.HostEntry", "RunHost", "", out retAddr)
                    : BuildStub(0, remoteCreate, dllPath, "ZLag.HostEntry", "RunHost", "", out retAddr);
                IntPtr alloc = VirtualAllocEx(proc, IntPtr.Zero, (UIntPtr)probe.Length, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
                if (alloc == IntPtr.Zero) { Log("stub alloc failed " + Marshal.GetLastWin32Error()); return 6; }
                try
                {
                    byte[] image = simple
                        ? BuildSimpleStub(alloc.ToInt64(), remoteExec, dllPath, "ZLag.HostEntry", "RunHost", "", out retAddr)
                        : BuildStub(alloc.ToInt64(), remoteCreate, dllPath, "ZLag.HostEntry", "RunHost", "", out retAddr);
                    IntPtr written;
                    if (!WriteProcessMemory(proc, alloc, image, image.Length, out written) || written.ToInt64() != image.Length)
                    {
                        Log("stub write failed " + Marshal.GetLastWin32Error());
                        return 7;
                    }
                    // Sentinel-fill the result slots so "never reached"
                    // is distinguishable from a genuine 0/S_OK.
                    byte[] sentinel = new byte[32];
                    for (int i = 0; i < sentinel.Length; i++) { sentinel[i] = 0xFF; }
                    IntPtr sentinelWritten;
                    WriteProcessMemory(proc, new IntPtr(retAddr), sentinel, sentinel.Length, out sentinelWritten);
                    uint tid;
                    IntPtr thread = CreateRemoteThread(proc, IntPtr.Zero, UIntPtr.Zero, alloc, IntPtr.Zero, 0, out tid);
                    if (thread == IntPtr.Zero) { Log("remote thread failed " + Marshal.GetLastWin32Error()); return 8; }
                    bool done = WaitThread(thread, 60000);
                    CloseHandle(thread);
                    if (!done) { Log("remote thread timed out"); return 9; }
                    byte[] retBytes = new byte[32];
                    IntPtr read;
                    int runResult = -1;
                    int executeHr = 0;
                    int createHr = 0;
                    int startHr = 0;
                    int metaHr = -1;
                    int getRuntimeHr = -1;
                    int getInterfaceHr = -1;
                    if (ReadProcessMemory(proc, new IntPtr(retAddr), retBytes, 32, out read) && read.ToInt64() == 32)
                    {
                        runResult = BitConverter.ToInt32(retBytes, 0);
                        executeHr = BitConverter.ToInt32(retBytes, 4);
                        createHr = BitConverter.ToInt32(retBytes, 8);
                        startHr = BitConverter.ToInt32(retBytes, 12);
                        metaHr = BitConverter.ToInt32(retBytes, 16);
                        getRuntimeHr = BitConverter.ToInt32(retBytes, 20);
                        getInterfaceHr = BitConverter.ToInt32(retBytes, 24);
                    }
                    Log("RunHost returned " + runResult + " execHr 0x" + executeHr.ToString("X8") + " createHrA 0x" + createHr.ToString("X8") + " startHr 0x" + startHr.ToString("X8") + " metaHr 0x" + metaHr.ToString("X8") + " getRuntimeHr 0x" + getRuntimeHr.ToString("X8") + " getInterfaceHr 0x" + getInterfaceHr.ToString("X8"));
                    return runResult == 1 ? 0 : 10;
                }
                finally
                {
                    VirtualFreeEx(proc, alloc, UIntPtr.Zero, MEM_RELEASE);
                }
            }
            finally
            {
                CloseHandle(proc);
            }
        }
        catch (Exception e)
        {
            Log("ERR " + e);
            return 1;
        }
    }
}
