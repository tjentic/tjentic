-- Open a tab in Ghostty and print its ID. The arguments are the process IDs that tj runs under,
-- one a line, then the folder, the command as a shell reads it, the title, and each variable as
-- NAME=value.
on run argv
	set ancestors to paragraphs of item 1 of argv
	set variables to {}
	if (count of argv) > 4 then set variables to items 5 thru -1 of argv
	tell application id "com.mitchellh.ghostty"
		-- The window tj runs in, whose terminal's foreground process is one of those.
		set ours to missing value
		repeat with candidate in windows
			repeat with surface in terminals of candidate
				if ancestors contains ((pid of surface) as text) then set ours to contents of candidate
			end repeat
		end repeat
		set settings to new surface configuration
		set initial working directory of settings to item 2 of argv
		set command of settings to item 3 of argv
		set environment variables of settings to variables
		-- The tab stays open after the client exits, so its last words can be read.
		set wait after command of settings to true
		if ours is missing value then
			set opened to new tab with configuration settings
		else
			set opened to new tab in ours with configuration settings
		end if
		set name override of opened to item 4 of argv
		return id of opened
	end tell
end run
