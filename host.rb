# frozen_string_literal: true
# Resolve tools from known installation locations, including GUI and SSH sessions.
module Host
  module_function

  def tool(name)
    paths = [File.join(Dir.home, '.local/bin'), '/opt/homebrew/bin', '/usr/local/bin', '/usr/bin']
    paths.concat(ENV.fetch('PATH', '').split(':').select { |path| path.start_with?('/') })
    paths.uniq.map { |dir| File.join(dir, name) }.find { |path| File.file?(path) && File.executable?(path) }
  end

  def launch(script, *arguments)
    args = ['/usr/bin/ruby', File.join(BASE, script), *arguments]
    env = {'LC_ALL'=>'en_US.UTF-8', 'PATH'=>[File.join(Dir.home,'.local/bin'), '/opt/homebrew/bin',
        '/usr/local/bin', '/usr/bin', '/bin', '/usr/sbin', '/sbin'].join(':')}
    options = {chdir: Dir.home, in: File::NULL, out: File::NULL, err: File::NULL}
    if (tmux = tool('tmux'))
      # A separate server avoids attaching to a user's unrelated terminal sessions.
      return system(env, tmux, '-L', File.basename(BASE), 'new-session', '-d', '-s',
                    'worker-' + SecureRandom.hex(8), *args, options)
    end
    pid = Process.spawn(env, *args, options.merge(pgroup: true))
    Process.detach(pid)
    true
  rescue SystemCallError
    false
  end
end
