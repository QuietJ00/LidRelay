# frozen_string_literal: true

module AgentShell
  OUTPUT_LIMIT = 6_000
  # Retain both headers and final totals without buffering unbounded output.
  class Capture
    def initialize
      @front="".b
      @tail="".b
    end

    def append(chunk)
      n=[OUTPUT_LIMIT - @front.bytesize, chunk.bytesize].min
      @front << chunk.byteslice(0,n)
      return if n==chunk.bytesize
      @tail << chunk.byteslice(n..-1)
      @tail=@tail.byteslice(-2400,2400) if @tail.bytesize>2400
    end

    def text
      return @front if @tail.empty?
      ending=(@front+@tail).byteslice(-2400,2400)
      @front.byteslice(0,3500)+"\n[output truncated: save to a workspace file and query smaller ranges]\n"+ending
    end
  end

  RUN_LIMIT = 45.0
  TERM_GRACE = 0.25

  PROFILE = <<~SBPL
    (version 1)
    (deny default)
    (import "dyld-support.sb")
    (allow sysctl-read)
    (allow file-read-metadata (literal (param "PARENT")))
    (allow file-read-metadata (literal "/Users") (literal "/Library") (literal "/System")
      (literal (param "USERHOME")) (literal (param "LOCAL")) (literal (param "SHARE"))
      (literal (param "BASE")) (literal (param "UV")) (literal (param "UVPY")))
    (allow file-read-metadata (literal "/") (literal "/usr") (literal "/dev"))
    (allow file-write-data (literal "/dev/null"))
    (allow file-read* (literal "/private/var/select/sh") (subpath "/Library/Ruby"))
    (allow file-read* file-map-executable (subpath (param "PYROOT")) (subpath (param "VENV")))
    (allow process-exec (subpath (param "PYROOT")) (subpath (param "VENV")))
    (allow process-fork)
    (allow signal (target self))
    (allow process-exec
      (subpath "/bin") (subpath "/usr/bin"))
    (allow file-read* file-map-executable
      (subpath "/bin") (subpath "/usr/bin")
      (subpath "/usr/lib") (subpath "/usr/share")
      (subpath "/System/Library")
      (subpath "/System/Cryptexes/OS/System/Library")
      (subpath "/System/Cryptexes/OS/usr/lib")
      (subpath "/System/Volumes/Preboot/Cryptexes/OS/System/Library")
      (subpath "/System/Volumes/Preboot/Cryptexes/OS/usr/lib"))
    (allow file-read* (literal "/dev/null") (literal "/dev/urandom"))
    (allow file-read* file-write* (subpath (param "WORK")))
  SBPL

  PARSER_PROFILE = PROFILE + <<~SBPL
    (allow file-read-metadata (literal (param "RUNS")))
    (allow file-read* file-map-executable (subpath "/Library/Developer/CommandLineTools/usr")
      (subpath (param "NODE")))
    (allow process-exec (literal "/Library/Developer/CommandLineTools/usr/bin/swift-frontend")
      (literal (param "NODEBIN")))
  SBPL

  class << self
    def run(workspace, command, parser: false, tools: [])
      output = Capture.new
      timed_out = false
      work = File.realpath(workspace)
      runs = File.join(BASE, 'runs')
      unless File.basename(work) == 'work' && File.dirname(File.dirname(work)) == runs && File.directory?(work)
        raise ArgumentError, "expected a lidrelay run workspace"
      end

      profile=(parser ? PARSER_PROFILE : PROFILE).dup
      params=[]
      bins=[]
      tools.uniq.each_with_index do |root,i|
        next unless File.directory?(root)
        unless root.match?(%r{\A(?:/opt/homebrew|/usr/local)/Cellar/[a-z0-9+_.@-]+/[^/:]+\z}) && File.realpath(root)==root
          raise ArgumentError,'Invalid package path'
        end
        params.concat(['-D',"PKG#{i}=#{root}"])
        profile+="\n(allow file-read* file-map-executable process-exec (subpath (param \"PKG#{i}\")))"
        bins<<File.join(root,'bin')
      end
      reader, writer = IO.pipe
      venv = File.join(BASE,'doc-runtime')
      python = File.dirname(File.dirname(File.realpath(File.join(venv,'bin/python'))))
      env = { "HOME" => work, "TMPDIR" => work, "PATH" => "#{venv}/bin:/usr/bin:/bin", "LC_ALL"=>"en_US.UTF-8", "PYTHONDONTWRITEBYTECODE"=>"1","PYEXE"=>"#{venv}/bin/python","RUBYOPT"=>"--disable-gems" }
      env['PATH']=(bins+[env['PATH']]).join(':')
      deadline = monotonic + RUN_LIMIT
      pid = Process.spawn(
        env, "/usr/bin/sandbox-exec", "-D", "RUNS=#{runs}", "-D", "NODE=#{File.join(BASE,WEB_NODE)}", "-D", "NODEBIN=#{File.join(BASE,WEB_NODE,'bin/node')}", "-D", "WORK=#{work}", "-D", "PARENT=#{File.dirname(work)}",
        "-D", "USERHOME=#{Dir.home}", "-D", "LOCAL=#{Dir.home}/.local",
        "-D", "SHARE=#{Dir.home}/.local/share", "-D", "BASE=#{File.dirname(venv)}",
        "-D", "UV=#{File.dirname(File.dirname(python))}", "-D", "UVPY=#{File.dirname(python)}", "-D", "PYROOT=#{python}", "-D", "VENV=#{venv}", *params, "-p", profile,
        "/bin/sh", "-c", command,
        chdir: work, unsetenv_others: true, close_others: true, pgroup: true, rlimit_fsize: 32*1024*1024, rlimit_cpu: 40,
        in: File::NULL, out: writer, err: writer
      )
      writer.close

      eof = false
      status = nil
      loop do
        unless eof
          chunk = reader.read_nonblock(4096, exception: false)
          eof = chunk.nil?
          # Keep draining after the cap so a full pipe cannot stall the command.
          output.append(chunk) if chunk.is_a?(String)
        end

        RunControl.check if defined?(RunControl)
        if eof && !timed_out
          finished = Process.waitpid2(pid, Process::WNOHANG)
          if finished
            status = finished.last
            pid = nil
            break
          end
        end

        now = monotonic
        if now >= deadline
          break if timed_out

          # Keep the leader unreaped until the last group signal has been sent.
          timed_out = true
          signal_group("TERM", pid)
          deadline = now + TERM_GRACE
        end
        IO.select(eof ? nil : [reader], nil, nil, [deadline - now, 0.05].min)
      end

      code = timed_out ? 124 : (status.exitstatus || 128 + status.termsig)
      result(code, output.text, timed_out)
    rescue ArgumentError, SystemCallError, IOError => error
      result(125, "AgentShell: #{error.class}: #{error.message}\n", timed_out)
    ensure
      begin
        if pid
          signal_group("KILL", pid)
          Process.waitpid(pid)
        end
      rescue Errno::ECHILD
        # The child has already been reaped.
      ensure
        writer.close if writer && !writer.closed?
        reader.close if reader && !reader.closed?
      end
    end

    private

    def monotonic
      Process.clock_gettime(Process::CLOCK_MONOTONIC)
    end

    def signal_group(signal, pid)
      Process.kill(signal, -pid)
    rescue Errno::ESRCH
      # The process group has exited.
    end

    def result(code, output, timed_out)
      utf8 = output.byteslice(0, OUTPUT_LIMIT).force_encoding(Encoding::UTF_8)
      { "exit" => code, "output" => utf8.scrub(""), "timed_out" => timed_out }
    end
  end
end