# frozen_string_literal: true
require 'json'
require 'open3'

module GitHubRepo
  NAME = /[A-Za-z0-9][A-Za-z0-9_.-]{0,99}/
  REQUEST = /\A(?:깃허브|github)(?:에)?\s+(?:테스트용\s+)?비공개\s+(?:레포(?:지토리)?|저장소)(?:를)?\s+["']?(#{NAME})["']?(?:을|를)?\s+(?:생성|만들)(?:해|어)?\s*(?:줘|주세요)?[.!]?\z/i
  def self.parse(text)
    text.strip[REQUEST,1]
  end

  def self.call_cli(*args)
    binary=[File.join(Dir.home,'.local/bin/gh'),'/opt/homebrew/bin/gh','/usr/local/bin/gh'].find{|p| File.executable?(p)}
    raise 'GitHub CLI 설치가 필요합니다.' unless binary
    env={'GH_HOST'=>'github.com','GH_PROMPT_DISABLED'=>'1','GH_NO_UPDATE_NOTIFIER'=>'1','GH_TOKEN'=>nil,'GITHUB_TOKEN'=>nil}
    output,_,status=Open3.capture3(env,binary,'api','--hostname','github.com',*args)
    raise 'GitHub 요청 실패 · 계정 권한과 중복 이름을 확인하세요.' unless status.success?
    JSON.parse(output)
  end

  def self.create(name,preview:false,interactive:false)
    raise '저장소 이름을 확인하세요.' unless name.match?(/\A#{NAME}\z/) && !name.end_with?('.git','.')
    return "GitHub · 비공개 저장소 #{name} 생성 예정" if preview
    begin
      owner=call_cli('user').fetch('login')
    rescue StandardError
      raise 'GitHub 인증이 필요합니다. gh auth login --hostname github.com --web 실행 후 다시 시도하세요.'
    end
    if interactive
      print "#{owner}/#{name} 비공개 저장소를 생성할까요? [y/N] "
      return '취소했습니다.' unless STDIN.gets.to_s.strip.downcase=='y'
    end
    result=call_cli('--method','POST','user/repos','-f',"name=#{name}",'-F','private=true','-F','auto_init=false')
    verified=call_cli("repos/#{owner}/#{name}")
    unless verified['id']==result['id'] && verified['private']==true && verified['visibility']=='private' && verified['full_name']=="#{owner}/#{name}"
      raise '저장소 생성 후 공개 범위를 확인하지 못했습니다. GitHub에서 확인하세요.'
    end
    "https://github.com/#{owner}/#{name}"
  end
end

if $PROGRAM_NAME==__FILE__
  begin
    request=JSON.parse(STDIN.read)
    name=GitHubRepo.parse(request.fetch('text'))
    abort '요청 형식을 확인하세요.' unless name
    puts GitHubRepo.create(name,preview:request['preview']==true)
  rescue StandardError=>e
    warn e.message
    exit 1
  end
end
