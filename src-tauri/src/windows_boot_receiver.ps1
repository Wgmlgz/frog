$ErrorActionPreference = 'Stop'
$name = 'com.wgmlgz.frog.lan-power'
$task = Get-ScheduledTask -TaskName $name -TaskPath '\' -ErrorAction SilentlyContinue

switch ($env:FROG_BOOT_OPERATION) {
    'status' {
        if ($task -and $task.Settings.Enabled) { 'true' } else { 'false' }
    }
    'enable' {
        $exe = $env:FROG_BOOT_EXECUTABLE
        $tokenPath = $env:FROG_BOOT_TOKEN_PATH
        if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Frog executable was not found' }
        if (!$tokenPath) { throw 'Frog API token path is missing' }

        $user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
        $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType S4U -RunLevel Limited
        $action = New-ScheduledTaskAction -Execute $exe -Argument ('--lan-receiver "{0}"' -f $tokenPath)
        $trigger = New-ScheduledTaskTrigger -AtStartup
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
            -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew

        Register-ScheduledTask -TaskName $name -TaskPath '\' -Action $action -Trigger $trigger `
            -Principal $principal -Settings $settings -Description 'Starts the Frog LAN power API before sign-in.' `
            -Force | Out-Null
        try {
            Start-ScheduledTask -TaskName $name -TaskPath '\'
        } catch {
            if (!$task) { Unregister-ScheduledTask -TaskName $name -TaskPath '\' -Confirm:$false }
            throw
        }
    }
    'disable' {
        if ($task) {
            if ($task.State -eq 'Running' -or $task.State -eq 'Queued') {
                Stop-ScheduledTask -TaskName $name -TaskPath '\'
            }
            Unregister-ScheduledTask -TaskName $name -TaskPath '\' -Confirm:$false
        }
    }
    default { throw 'Unknown Frog startup operation' }
}
