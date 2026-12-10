# Render only generated artifacts or an inert static HTML snapshot. Never run app code.
module VisualChecks
  module_function
  def run(s,job)
    info=s['info']
    s.delete('visual_samples')
    info.delete('layout')
    checks=[]
    if s['kind']=='document' && s['rendered']
      dir=File.join(job,s['rendered'].fetch('dir'))
      checks=s['document_formats'] & %w[pdf pptx xlsx docx]
    elsif s['kind']=='run'
      html=s['files'].keys.find{|p|File.basename(p)=='index.html'}
      if html && AgentExtensions.browser?(s)
        return
      elsif html && !s['files'][html].match?(/<(?:link|script|iframe|object|embed)\b|http-equiv\s*=\s*["']?refresh/i)
        dir=Dir.mktmpdir('layout-',job)
        File.write(File.join(dir,'page.html'),s['files'][html])
        checks=['html']
      elsif html
        info['layout']='동적 웹 검사에는 격리 브라우저 활성화 필요'
      end
    end
    return if checks.empty?
    notes=[]; errors=[]
    checks.each do |fmt|
      begin
        row=probe(dir,fmt,s)
        notes<<row.fetch('note')
        errors.concat(Array(row['errors']))
        Array(row['images']).each do |name|
          path=File.join(dir,name)
          next unless File.file?(path) && File.realpath(path)==path && File.size(path)<3_000_000
          (s['visual_samples']||=[])<<[File.basename(dir),name,Digest::SHA256.file(path).hexdigest]
        end
      rescue StandardError
        notes<<"#{fmt.upcase} 화면 미확인"
      end
    end
    info['layout']=notes.join(' · ')
    unless errors.empty?
      info['verification']='failed: layout · '+errors.take(4).join(', ')
      s['failure_evidence']=Array(s['failure_evidence'])+[{'check'=>'layout','diagnostics'=>errors.take(6)}]
    end
  end
  def probe(dir,fmt,s)
    if %w[html pdf].include?(fmt)
      cmd=['/usr/bin/swift',File.join(__dir__,'LayoutProbe.swift'),fmt]
    elsif fmt=='docx'
      row={'note'=>'DOCX'}
    else
      cmd=[File.join(BASE,'doc-runtime/bin/python'),'-I','-B',File.join(__dir__,'layout_check.py'),fmt,s['slide_source'] ? 'edit':'new']
    end
    if cmd
      rc,out,_=capture(cmd,dir,35,"layout-#{fmt}",dir,AUTH_ENV)
      raise 'renderer' unless rc==0
      row=JSON.parse(out)
    end
    if %w[pptx xlsx docx].include?(fmt) && !s['slide_source']
      name="document.#{fmt}"
      rc,_,_=capture(['/usr/bin/qlmanage','-t','-s','900','-o','.',name],dir,15,"preview-#{fmt}",dir,AUTH_ENV)
      if rc==0 && File.file?(File.join(dir,name+'.png'))
        row['images']=[name+'.png']
        row['note']+=' · 첫 화면 렌더'
      else
        row['note']+=' · 화면 미확인'
      end
    end
    row
  end
  def samples(s,job)
    Array(s['visual_samples']).take(3).map do |dir,name,sha|
      next unless dir.match?(/\A(?:layout|render)-[\w-]+\z/) && name.match?(/\A[\w.-]+\.png\z/)
      file=File.join(job,dir,name)
      file if File.file?(file) && File.realpath(file)==file && Digest::SHA256.file(file).hexdigest==sha
    end.compact
  end
end
