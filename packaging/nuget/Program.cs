using System.Diagnostics;
using System.Runtime.InteropServices;

string os;
if (OperatingSystem.IsLinux())
    os = "linux";
else if (OperatingSystem.IsMacOS())
    os = "macos";
else if (OperatingSystem.IsWindows())
    os = "windows";
else
{
    Console.Error.WriteLine($"Unsupported OS: {RuntimeInformation.OSDescription}");
    return 1;
}

string arch = RuntimeInformation.ProcessArchitecture switch
{
    Architecture.X64 => "x86_64",
    Architecture.Arm64 => "aarch64",
    _ => string.Empty
};

if (string.IsNullOrEmpty(arch))
{
    Console.Error.WriteLine($"Unsupported architecture: {RuntimeInformation.ProcessArchitecture}");
    return 1;
}

string binaryName = OperatingSystem.IsWindows() ? "starry.exe" : "starry";
string assetPath = Path.Combine(AppContext.BaseDirectory, "native", $"{os}-{arch}", binaryName);

if (!File.Exists(assetPath))
{
    Console.Error.WriteLine($"Native binary not found: {assetPath}");
    return 1;
}

if (!OperatingSystem.IsWindows())
{
    try
    {
        File.SetUnixFileMode(
            assetPath,
            UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute |
            UnixFileMode.GroupRead | UnixFileMode.GroupExecute |
            UnixFileMode.OtherRead | UnixFileMode.OtherExecute);
    }
    catch
    {
        // Ignore if filesystem does not allow chmod (already executable).
    }
}

var psi = new ProcessStartInfo
{
    FileName = assetPath,
    UseShellExecute = false
};

foreach (var arg in args)
    psi.ArgumentList.Add(arg);

using var process = Process.Start(psi);
if (process is null)
{
    Console.Error.WriteLine($"Failed to start: {assetPath}");
    return 1;
}

process.WaitForExit();
return process.ExitCode;
