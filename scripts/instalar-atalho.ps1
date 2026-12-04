# Cria (ou atualiza) o atalho "Promo" no menu Iniciar do usuário apontando para dist\Promo.exe.
# O atalho leva o AppUserModelID igual ao "identifier" do tauri.conf.json: é com ele que o
# Windows mostra as notificações do app como "Promo".
# Uso:  .\scripts\instalar-atalho.ps1            (cria/atualiza)
#       .\scripts\instalar-atalho.ps1 -Remover   (apaga o atalho)
#       .\scripts\instalar-atalho.ps1 -DryRun    (só mostra o que faria)
param([switch]$Remover, [switch]$DryRun)
$ErrorActionPreference = 'Stop'

$raiz = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $raiz 'dist\Promo.exe'
$conf = Get-Content (Join-Path $raiz 'app\src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
$aumid = $conf.identifier
$atalho = Join-Path ([Environment]::GetFolderPath('Programs')) 'Promo.lnk'

if ($Remover) {
    if ($DryRun) { "removeria $atalho"; return }
    if (Test-Path $atalho) { Remove-Item $atalho; "removido: $atalho" } else { "não existia: $atalho" }
    return
}
if (-not (Test-Path $exe)) { throw "não achei ${exe}: rode o build e copie para dist\Promo.exe antes" }
if ($DryRun) { "criaria $atalho -> $exe (AUMID $aumid)"; return }

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class AtalhoPromo {
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")] class ShellLink {}

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
    interface IShellLinkW {
        void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] System.Text.StringBuilder f, int c, IntPtr fd, uint fl);
        void GetIDList(out IntPtr p); void SetIDList(IntPtr p);
        void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] System.Text.StringBuilder s, int c);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string s);
        void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] System.Text.StringBuilder s, int c);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string s);
        void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] System.Text.StringBuilder s, int c);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string s);
        void GetHotkey(out short k); void SetHotkey(short k);
        void GetShowCmd(out int c); void SetShowCmd(int c);
        void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] System.Text.StringBuilder s, int c, out int i);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string s, int i);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string s, uint r);
        void Resolve(IntPtr h, uint f);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string s);
    }

    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    struct PropertyKey { public Guid fmtid; public uint pid; }

    [StructLayout(LayoutKind.Explicit)]
    struct PropVariant { [FieldOffset(0)] public ushort vt; [FieldOffset(8)] public IntPtr p; }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
    interface IPropertyStore {
        void GetCount(out uint c); void GetAt(uint i, out PropertyKey k);
        void GetValue(ref PropertyKey k, out PropVariant v);
        void SetValue(ref PropertyKey k, ref PropVariant v);
        void Commit();
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("0000010b-0000-0000-C000-000000000046")]
    interface IPersistFile {
        void GetClassID(out Guid g); [PreserveSig] int IsDirty();
        void Load([MarshalAs(UnmanagedType.LPWStr)] string f, uint m);
        void Save([MarshalAs(UnmanagedType.LPWStr)] string f, bool r);
        void SaveCompleted([MarshalAs(UnmanagedType.LPWStr)] string f);
        void GetCurFile([MarshalAs(UnmanagedType.LPWStr)] out string f);
    }

    public static void Criar(string lnk, string exe, string dir, string desc, string aumid) {
        var link = (IShellLinkW)new ShellLink();
        link.SetPath(exe);
        link.SetWorkingDirectory(dir);
        link.SetDescription(desc);
        link.SetIconLocation(exe, 0);
        var store = (IPropertyStore)link;
        var key = new PropertyKey { fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), pid = 5 };
        var val = new PropVariant { vt = 31 /* VT_LPWSTR */, p = Marshal.StringToCoTaskMemUni(aumid) };
        try { store.SetValue(ref key, ref val); store.Commit(); }
        finally { Marshal.FreeCoTaskMem(val.p); }
        ((IPersistFile)link).Save(lnk, true);
    }
}
'@

[AtalhoPromo]::Criar($atalho, $exe, (Split-Path $exe), 'Monitor pessoal de promoções', $aumid)
"atalho: $atalho -> $exe (AUMID $aumid)"
