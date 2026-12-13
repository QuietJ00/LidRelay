# Fail closed on source builds, casks, third-party taps, missing or mismatched provenance.
module BottleTrust
  module_function
  def check!(brew,name)
    target="homebrew/core/#{name}"
    deps=PackageCatalog.command(brew,'deps','--full-name','--formula',target).split
    tokens=([name]+deps.map{|dep|dep.sub(%r{\Ahomebrew/core/},'')}).uniq
    paths=tokens.map do |token|
      raise '외부 의존성은 설치할 수 없습니다.' unless PackageCatalog::NAME.match?(token)
      verify!(brew,token)
    end
    paths.each do |path,sha|
      raise '설치 파일이 변경되었습니다.' unless File.file?(path) && !File.symlink?(path) && Digest::SHA256.file(path).hexdigest==sha
    end
    tokens.zip(paths.map(&:last)).to_h
  end

  def verify!(brew,name)
    qualified="homebrew/core/#{name}"
    info=PackageCatalog.verify_origin(brew,'formula',name)
    raise '지원이 종료된 패키지입니다.' if info['disabled'] || info['deprecated']
    path=PackageCatalog.command(brew,'--cache','--force-bottle',qualified).strip
    file=File.basename(path).sub(/\A[0-9a-f]{64}--/,'')
    raise '공식 바이너리가 필요합니다.' unless path.start_with?('/') && file.start_with?("#{name}--") && file.match?(/\.bottle(?:\.\d+)?\.tar\.gz\z/)
    PackageCatalog.command(brew,'fetch','--force-bottle','--formula',qualified)
    raise '설치 파일을 확인하세요.' unless File.file?(path) && !File.symlink?(path)
    sha=Digest::SHA256.file(path).hexdigest
    bottles=info.dig('bottle','stable','files') || {}
    raise '공식 파일과 체크섬이 다릅니다.' unless bottles.values.any?{|b| b['sha256']==sha && b['url'].to_s.start_with?('https://ghcr.io/v2/homebrew/core/')}
    attest!(path,file,sha)
    version=info.fetch('versions').fetch('stable')
    version+="_#{info['revision']}" if info['revision'].to_i>0
    raise '공식 바이너리 버전이 다릅니다.' unless file.start_with?("#{name}--#{version}.")
    [path,sha,version]
  end

  def attest!(path,file,sha)
    gh=[File.join(Dir.home,'.local/bin/gh'),'/opt/homebrew/bin/gh','/usr/local/bin/gh'].find{|p|File.executable?(p)}
    raise '실행 Mac에서 GitHub CLI 설치와 로그인이 필요합니다.' unless gh
    Dir.mktmpdir('attest-',BASE) do |tmp|
      env=ENV.keys.reject{|k|%w[HOME USER LOGNAME LANG TMPDIR LC_ALL].include?(k)}.to_h{|k|[k,nil]}
      env.merge!('PATH'=>'/usr/bin:/bin','GH_HOST'=>'github.com','GH_PROMPT_DISABLED'=>'1')
      rc,out,_=capture([gh,'attestation','verify',path,'--repo','Homebrew/homebrew-core','--format','json'],tmp,60,'attest',tmp,env)
      ok=rc==0 && JSON.parse(out).any? do |entry|
        Array(entry.dig('verificationResult','statement','subject')).any?{|s|s['name']==file && s.dig('digest','sha256')==sha}
      end
      raise 'GitHub 빌드 증명을 확인하지 못했습니다.' unless ok
    end
  end
end
