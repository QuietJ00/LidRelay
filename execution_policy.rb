# frozen_string_literal: true
# Pure verification policy for lidrelay.rb (Ruby 2.6+). No file, network or process access.
# Standalone check: /usr/bin/ruby --disable-gems execution_policy.rb
require 'json'
require 'digest'

module ExecutionPolicy
  KEY_VERSION='execution-policy-v1'
  MAX_TEXT=20_000
  MAX_DEPTH=32
  STATE=/\A\s*(passed|failed|blocked)(?::|\s*\z)/
  VOLATILE_KEY=/\A(?:at|pid|port|seed|time|timestamp|date|started|finished|elapsed|duration|delay_seconds|cycle|attempts?|retry|retries|round|run_id|.+_(?:at|utc|seconds|ms))\z/i
  SECRET_KEY=/api[_-]?key|token|secret|passw(?:or)?d|cookie|authorization|credential|private[_-]?key/i
  ANSI=/\e\[[0-9;?]*[ -\/]*[@-~]/
  SECRETS=[
    /-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)/m,
    /(?:sk-(?:proj-|ant-)?[A-Za-z0-9_-]{20,}|github_pat_[A-Za-z0-9_]{20,}|gh[pousr]_[A-Za-z0-9]{25,}|AIza[A-Za-z0-9_-]{30,})/,
    /\b(?:bearer|basic)\s+[A-Za-z0-9._~+\/=-]{8,}/i
  ].freeze
  SECRET_HEADER=/^([ \t]*(?:set-cookie|cookie|(?:proxy-)?authorization)[ \t]*:)[^\r\n]*/i
  KEY_VALUE=/(?<![A-Za-z0-9])((?:api[_-]?key|access[_-]?token|auth[_-]?token|refresh[_-]?token|(?<!unexpected )token|secret|password|passwd|cookie|authorization)["']?[ \t]*[:=][ \t]*)(?:"(?:\\[^\r\n]|[^"\\\r\n])*(?:"|(?=\r?$))|'(?:\\[^\r\n]|[^'\\\r\n])*(?:'|(?=\r?$))|[^\s"',;]+)/i
  CONTROL=/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/
  URL=%r{\b([a-z][a-z0-9+.-]*)://(?:[^/\s'"<>?@#]*@)?([^/\s:'"<>?#]*)[^\s'"<>]*}i
  EMAIL=/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/
  PATH=%r{(?<![\w.~/-])~?(?:/[^/\s:'"()\[\]<>,;`]+)+/([^/\s:'"()\[\]<>,;`]*)}
  RUN_ID=/\bdev-\d{8}-\d{6}-[a-f0-9]{6}\b/
  TIMESTAMP=/\b\d{4}-\d{2}-\d{2}(?:[T ]\d{2}:\d{2}(?::\d{2}(?:[.,]\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?)?\b/
  CLOCK=/(?<![\w:.])\d{1,2}:\d{2}:\d{2}(?:[.,]\d+)?(?![\w:])/
  SEED=/--seed[=\s]+\d+/
  PID=/\bpid[\s=:#]*\d+/i
  HOST_PORT=/\b((?:\d{1,3}\.){3}\d{1,3}|localhost):\d{2,5}\b/i
  DURATION=/\b\d+(?:\.\d+)?\s?(?:ms|us|ns|s|secs?|seconds?|mins?|minutes?)\b/i
  HEX=/\b(?:0x)?[0-9a-f]{12,}\b/i
  RANDOM_SUFFIX=/(?<=[-.])(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{6,11}\b/i
  CYCLE=/\bcycle\s*#?\d+/i
  ROUND=/\b\d+차/
  WEB_LOG=/\bweb-\d+-/

  module_function

  # Lowercase 'status' or 'status: detail' in a string or symbol.
  # 'not run', 'partial', other casing and unknown values are unverified.
  def verification_state(verification)
    text=(verification.is_a?(String) || verification.is_a?(Symbol)) ? utf8(verification) : nil
    match=text && STATE.match(text)
    match ? match[1] : 'unverified'
  end

  # Stable SHA256 of the failure cause without secrets, directories, run ids, retry counters, times, ports,
  # URL credentials or e-mail addresses. nil unless failed.
  def failure_key(verification,diagnostic)
    return nil unless verification_state(verification)=='failed'
    Digest::SHA256.hexdigest(JSON.generate([KEY_VERSION,normalize_text(verification),canonical(diagnostic)]))
  end

  def canonical(value,parents=[])
    return '<cycle>' if parents.any? {|parent| parent.equal?(value)}
    return '<deep>' if parents.size>=MAX_DEPTH
    case value
    when Hash
      nested=parents+[value]
      pairs=value.each_with_object([]) do |(k,v),out|
        key=utf8(k)
        next if VOLATILE_KEY.match?(key)
        out << [key,SECRET_KEY.match?(key) ? '[redacted]' : canonical(v,nested)]
      end
      pairs.sort_by {|pair| JSON.generate(pair)}.to_h
    when Array
      nested=parents+[value]
      value.map {|v| canonical(v,nested)}
    when Integer,true,false,nil then value
    else normalize_text(value)
    end
  end

  def normalize_text(value)
    t=utf8(value)[0,MAX_TEXT].gsub(ANSI,'')
    t=t.gsub(SECRET_HEADER,'\1[redacted]')
    SECRETS.each {|re| t=t.gsub(re,'[redacted]')}
    t=t.gsub(KEY_VALUE,'\1[redacted]').gsub(CONTROL,' ').gsub(URL) { "#{$1.downcase}://#{$2.downcase}" }
    t=t.gsub(EMAIL,'<email>').gsub(PATH,'\1').gsub(RUN_ID,'<run>').gsub(TIMESTAMP,'<time>').gsub(CLOCK,'<time>')
    t=t.gsub(SEED,'--seed <n>').gsub(PID,'pid <n>').gsub(HOST_PORT,'\1:<port>').gsub(DURATION,'<duration>')
    t=t.gsub(HEX,'<hex>').gsub(RANDOM_SUFFIX,'<id>').gsub(CYCLE,'cycle <n>').gsub(ROUND,'<n>차').gsub(WEB_LOG,'web-<n>-')
    t.downcase.gsub(/\s+/,' ').strip
  end

  def utf8(value)
    value.to_s.dup.force_encoding(Encoding::UTF_8).scrub
  end

  private_class_method :canonical,:normalize_text,:utf8
end

if $PROGRAM_NAME==__FILE__
  policy=ExecutionPolicy
  results=[]
  check=lambda {|name,ok| results << [name,ok==true]}
  {'passed: 5/5 independent assertions'=>'passed','failed: baseline exit 1'=>'failed','blocked: sandbox unavailable'=>'blocked',
   'not run: repository commands are not run automatically'=>'unverified','partial: 1/2 scripts passed'=>'unverified',
   'passed'=>'passed','  failed: indented'=>'failed','Passed: wrong case'=>'unverified','passedx: prefix'=>'unverified','failed'=>'failed',
   ''=>'unverified'}.each {|v,want| check.call("state #{v.inspect}",policy.verification_state(v)==want)}
  [nil,42,{'status'=>'failed'}].each {|v| check.call("state non-string #{v.inspect}",policy.verification_state(v)=='unverified')}
  check.call('state symbol',policy.verification_state(:failed)=='failed')
  check.call('state invalid bytes',policy.verification_state("failed: \xFF".b)=='failed')

  verification='failed: baseline exit 1, candidate tests exit 1'
  a="/Users/alice/.local/share/lidrelay/runs/dev-20000101-000000-abcdef/verification/greet_test.rb:7:in `<main>': Case failed (RuntimeError)\nRun options: --seed 1111\nFinished in 0.0123s at 2026-12-10T13:32:40Z (pid 4242, #<Object:0x00007f8b1c0a2b48>)\nAuthorization: Bearer abcdefghijklmnop\nserver http://127.0.0.1:54321/health cycle 1"
  b="/private/var/folders/xy/T/verify-1/greet_test.rb:7:in `<main>': Case failed (RuntimeError)\nRun options: --seed 98765\nFinished in 2.5s at 2026-12-11T01:02:03Z (pid 99, #<Object:0x00006000aabbccdd>)\nAuthorization: Bearer zyxwvutsrqponmlk\nserver http://127.0.0.1:61000/health cycle 3"
  key=policy.failure_key(verification,a)
  check.call('failure key is SHA256 hex',key.is_a?(String) && key.match?(/\A[0-9a-f]{64}\z/))
  check.call('volatile paths, ids, times, ports and secrets ignored',key==policy.failure_key(verification,b))
  check.call('deterministic',key==policy.failure_key(verification.dup,a.dup))
  check.call('different assertion changes key',key!=policy.failure_key(verification,a.sub('Case failed','Expected Hello, Neo!')))
  check.call('different exit code changes key',key!=policy.failure_key('failed: baseline exit 2, candidate tests exit 1',a))
  check.call('file basename kept',policy.failure_key('failed: x','/tmp/a/greet.rb:3: boom')!=policy.failure_key('failed: x','/tmp/a/greet_test.rb:3: boom'))
  check.call('directory ignored',policy.failure_key('failed: x','/tmp/a/greet.rb:3: boom')==policy.failure_key('failed: x','/var/folders/q/greet.rb:3: boom'))

  ev1=[{'script'=>'candidate-tests','exit'=>1,'diagnostics'=>a,'at'=>'2026-12-10T00:00:00Z'}]
  ev2=[{'at'=>'2026-12-11T09:09:09Z','diagnostics'=>b,'exit'=>1,'script'=>'candidate-tests'}]
  check.call('structured evidence ignores key order and volatile keys',policy.failure_key(verification,ev1)==policy.failure_key(verification,ev2))
  check.call('structured exit code matters',policy.failure_key(verification,ev1)!=policy.failure_key(verification,[ev1[0].merge('exit'=>2)]))
  check.call('structured secret values ignored',policy.failure_key(verification,{'api_key'=>'one','exit'=>1})==policy.failure_key(verification,{'api_key'=>'two','exit'=>1}))
  check.call('structured retry counters ignored',policy.failure_key(verification,{'cycle'=>1,'attempt'=>1,'exit'=>1})==policy.failure_key(verification,{'cycle'=>3,'attempt'=>2,'exit'=>1}))
  check.call('duplicate symbol and string keys deterministic',policy.failure_key(verification,{:exit=>1,'exit'=>2})==policy.failure_key(verification,{'exit'=>2,:exit=>1}))
  cyclic={'exit'=>1}
  cyclic['self']=cyclic
  cyclic['list']=[cyclic,cyclic]
  check.call('cyclic diagnostics tolerated',policy.failure_key(verification,cyclic).is_a?(String))
  deep=[]
  100.times { deep=[deep] }
  check.call('deep diagnostics bounded',policy.failure_key(verification,deep).is_a?(String))
  check.call('invalid key bytes tolerated',policy.failure_key(verification,{"bad \xFF".b=>'x'}).is_a?(String))

  t1='failed: token=ghp_'+'a'*30
  t2='failed: token=ghp_'+'b'*30
  check.call('secret value ignored',policy.failure_key(t1,nil)==policy.failure_key(t2,nil))
  quoted=%q{password="sample \"one\" tail" exit 1}
  check.call('quoted credential ignored',policy.failure_key(verification,quoted)==policy.failure_key(verification,%q{password="other sample" exit 1}))
  check.call('text after quoted credential kept',policy.failure_key(verification,quoted)!=policy.failure_key(verification,quoted.sub('exit 1','exit 2')))
  {'Cookie'=>['a=one; b=two','a=three; b=four'],'Set-Cookie'=>['a=one; b=two','a=three; b=four'],
   'Authorization'=>['Token secret_one','Token secret_two'],'Proxy-Authorization'=>['Token secret_one','Token secret_two']}.each do |header,(v1,v2)|
    first="#{header}: #{v1}\r\nassert left"
    second="#{header}: #{v2}\r\nassert left"
    check.call("#{header} values ignored",policy.failure_key(verification,first)==policy.failure_key(verification,second))
    check.call("assertion after #{header} kept",policy.failure_key(verification,first)!=policy.failure_key(verification,second.sub('left','right')))
  end
  check.call('parser token kept',policy.failure_key(verification,'unexpected token: ELSE')!=policy.failure_key(verification,'unexpected token: END'))
  check.call('assigned token ignored',policy.failure_key(verification,'token: sample_one')==policy.failure_key(verification,'token: sample_two'))
  check.call('URL credentials ignored',policy.failure_key('failed: x','clone https://abc123@localhost/r.git')==policy.failure_key('failed: x','clone https://zz99@localhost/r.git'))
  check.call('URL host kept',policy.failure_key('failed: x','clone https://u:p@github.com/r.git')!=policy.failure_key('failed: x','clone https://u:p@gitlab.com/r.git'))
  text=policy.send(:normalize_text,"password=hunter22 sk-ant-#{'x'*24} /Users/alice/x/y.rb someone@example.com")
  check.call('normalized text drops secrets and private paths',!text.include?('hunter22') && !text.include?('sk-ant') && !text.include?('alice') && !text.include?('example.com') && text.include?('y.rb'))

  ['passed: ok','blocked: sandbox unavailable','not run: pending','partial: 1/2',nil].each do |v|
    check.call("no key for #{v.inspect}",policy.failure_key(v,a).nil?)
  end
  check.call('failed without diagnostics',policy.failure_key('failed: exit 1',nil).is_a?(String))
  check.call('invalid bytes tolerated',policy.failure_key('failed: x',"bad \xFF byte".b).is_a?(String))
  check.call('non-JSON floats tolerated',policy.failure_key('failed: x',{'value'=>Float::NAN}).is_a?(String))
  big='x'*100_000
  check.call('large diagnostic bounded',policy.failure_key('failed: x',big)==policy.failure_key('failed: x',big+'tail'))

  failures=results.reject {|_,ok| ok}
  failures.each {|name,_| warn "FAIL #{name}"}
  puts "#{results.size-failures.size}/#{results.size} ExecutionPolicy checks passed"
  exit(failures.empty? ? 0 : 1)
end
