$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
function D($d) { if ($d) { $d.ToString('yyyy-MM-dd') } else { '' } }
$cs  = Get-CimInstance Win32_ComputerSystem
$os  = Get-CimInstance Win32_OperatingSystem
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object {
  [pscustomobject]@{ Name = [string]$_.Name; DriverVersion = [string]$_.DriverVersion; DriverDate = (D $_.DriverDate); Pnp = [string]$_.PNPDeviceID }
})
$disks = @(Get-PhysicalDisk | ForEach-Object {
  [pscustomobject]@{ Name = [string]$_.FriendlyName; Media = [string]$_.MediaType; Bus = [string]$_.BusType; Size = [int64]$_.Size }
})
[pscustomobject]@{
  Cpu = [string]$cpu.Name; Cores = [int]$cpu.NumberOfCores; Threads = [int]$cpu.NumberOfLogicalProcessors; Mhz = [int]$cpu.MaxClockSpeed
  RamBytes = [int64]$cs.TotalPhysicalMemory; Manufacturer = [string]$cs.Manufacturer; Model = [string]$cs.Model
  PcType = [int]$cs.PCSystemType; Batteries = @(Get-CimInstance Win32_Battery).Count
  Os = [string]$os.Caption; Build = [string]$os.BuildNumber
  Gpus = $gpus; Disks = $disks
} | ConvertTo-Json -Depth 4 -Compress
