"""生成文件预览要看的各类测试文件，内容都是编的。用法：python Make-PreviewFiles.py 目录

`--check-preview` 从环境变量 PARTITA_PREVIEW_FILES 里的目录拿它们。要装 Pillow。"""
import os,sys,shutil,zipfile,tarfile,io,gzip
from PIL import Image,ImageDraw
d=sys.argv[1]+'/'
os.makedirs(d,exist_ok=True)
def w(n,b): open(d+n,'wb').write(b if isinstance(b,bytes) else b.encode('utf-8'))
im=Image.new('RGBA',(300,200),(0,0,0,0)); g=ImageDraw.Draw(im); g.ellipse((20,20,280,180),fill=(220,60,40,160)); g.rectangle((0,0,60,60),fill=(30,120,220,255))
im.save(d+'图.png'); im.convert('RGB').save(d+'图.jpg',quality=92); im.convert('RGB').save(d+'图.bmp'); im.convert('RGB').save(d+'图.tiff'); im.save(d+'图.webp')
im.resize((64,64)).save(d+'图.ico',sizes=[(16,16),(32,32),(64,64)])
im.convert('P').save(d+'动.gif',save_all=True,append_images=[im.transpose(Image.FLIP_LEFT_RIGHT).convert('P')],duration=200)
ex=Image.Exif(); ex[0x0112]=6; im.convert('RGB').save(d+'转.jpg',exif=ex)
Image.new('RGB',(4000,3000),(10,200,90)).save(d+'大.jpg')
im.convert('RGB').save(d+'图.pdf',save_all=True,append_images=[im.convert('RGB').rotate(90,expand=True)],resolution=72)
w('文.txt','第一行\r\n第二行 abc\r\n'); w('国标.txt','中文内容，国标编码\n'.encode('gb18030')); w('十六.txt','\ufeff十六位'.encode('utf-16-le')); w('空.txt',''); w('长.txt','行 '*30000); w('假.txt',bytes(range(256))*20)
w('说明.md','# 标题\n\n- 一\n- [x] 二\n\n| 甲 | 乙 |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n')
w('表.csv','甲,乙\n"带,逗号",2\n')
def z(n,parts):
    with zipfile.ZipFile(d+n,'w',zipfile.ZIP_DEFLATED) as f:
        for k,v in parts: f.writestr(k,v)
z('包.zip',[('文件夹/',''),('文件夹/甲.txt','甲'*500),('乙.txt','乙')])
with tarfile.open(d+'包.tar','w') as t:
    for n in ['一.txt','目录/二.txt']:
        i=tarfile.TarInfo(n); i.size=3; t.addfile(i,io.BytesIO(b'abc'))
w('包.tar.gz',gzip.compress(open(d+'包.tar','rb').read())); w('包.tgz',gzip.compress(open(d+'包.tar','rb').read()))
b=io.BytesIO(); im.save(b,'PNG'); png=b.getvalue()
W='xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'
def p(t,s=None,x=''): return '<w:p>'+(f'<w:pPr><w:pStyle w:val="{s}"/></w:pPr>' if s else '')+f'<w:r><w:t>{t}</w:t></w:r>{x}</w:p>'
R='<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">%s</Relationships>'
rel=lambda i,t,m='':f'<Relationship Id="{i}" Type="x" Target="{t}"{m}/>'
z('文.docx',[('word/document.xml',f'<w:document {W}><w:body>{p("大标题","Title")}{p("一级","Heading1")}{p("正文一")}<w:tbl><w:tr><w:tc>{p("甲")}</w:tc><w:tc>{p("乙|丙")}</w:tc></w:tr></w:tbl>{p("带图","Heading 2","<w:drawing><a:blip r:embed=&quot;rId1&quot;/></w:drawing>".replace("&quot;",chr(34)))}{p("最后")}</w:body></w:document>'),
 ('word/_rels/document.xml.rels',R%(rel('rId1','media/a.png')+rel('rId2','http://x',' TargetMode="External"'))),('word/media/a.png',png)])
X='xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
z('表.xlsx',[('xl/workbook.xml',f'<workbook {X}><sheets><sheet name="第一张" sheetId="1" r:id="r1"/><sheet name="藏着" state="hidden" r:id="r2"/><sheet name="第二张" r:id="r2"/></sheets></workbook>'),
 ('xl/_rels/workbook.xml.rels',R%(rel('r1','worksheets/s1.xml')+rel('r2','/xl/worksheets/s2.xml'))),
 ('xl/sharedStrings.xml',f'<sst {X}><si><t>共享</t></si><si><r><t>分</t></r><r><t>段</t></r></si></sst>'),
 ('xl/worksheets/s1.xml',f'<worksheet {X}><sheetData><row><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c><c r="D1"><v>3.5</v></c></row><row hidden="1"><c r="A2"><v>9</v></c></row><row><c r="B3" t="inlineStr"><is><t>内联</t></is></c></row></sheetData></worksheet>'),
 ('xl/worksheets/s2.xml',f'<worksheet {X}><sheetData><row><c><v>1</v></c><c><v>2</v></c></row></sheetData></worksheet>')])
P='xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
def xf(x,y,w_,h,t='a:xfrm',rot=''): return f'<{t}{rot}><a:off x="{x}" y="{y}"/><a:ext cx="{w_}" cy="{h}"/></{t}>'
sp=lambda ph,look,body:f'<p:sp><p:nvSpPr><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr>{look}</p:spPr><p:txBody><a:bodyPr/>{body}</p:txBody></p:sp>'
para=lambda t,rp='',pp='':f'<a:p>{pp}<a:r><a:rPr {rp}/><a:t>{t}</a:t></a:r></a:p>'
s1=f'<p:sld {P}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val="lt2"/></a:solidFill></p:bgPr></p:bg><p:spTree><p:nvGrpSpPr/><p:grpSpPr/>'+sp('<p:ph type="title"/>','',para('幻灯片的标题'))+sp('',xf(600000,2000000,3000000,1500000,rot=' rot="1800000"')+'<a:prstGeom prst="roundRect"/><a:solidFill><a:srgbClr val="FFCC00"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val="333333"/></a:solidFill></a:ln>',para('转了三十度','sz="2000" b="1"','<a:pPr algn="ctr"/>'))+sp('',xf(5000000,2000000,4000000,2500000),para('第一条','sz="1800"','<a:pPr><a:buChar char="•"/></a:pPr>')+para('很长的一段文字会自动折行，看看折行以后的高度算得对不对，再长一点。'))+f'<p:pic><p:blipFill><a:blip r:embed="r3"/><a:srcRect l="20000" r="20000"/></p:blipFill><p:spPr>{xf(9500000,2000000,2000000,2000000)}</p:spPr></p:pic>'+sp('',xf(1000000,5000000,2000000,1000000)+'<a:prstGeom prst="ellipse"/><a:solidFill><a:schemeClr val="accent1"/></a:solidFill>','')+f'<p:grpSp><p:grpSpPr><a:xfrm><a:off x="6000000" y="5000000"/><a:ext cx="4000000" cy="1000000"/><a:chOff x="0" y="0"/><a:chExt cx="2000000" cy="1000000"/></a:xfrm></p:grpSpPr>'+sp('',xf(0,0,1000000,1000000)+'<a:solidFill><a:srgbClr val="00AA66"/></a:solidFill>',para('组里'))+'</p:grpSp></p:spTree></p:cSld></p:sld>'
s2=f'<p:sld {P}><p:cSld><p:spTree/></p:cSld></p:sld>'
z('片.pptx',[('ppt/presentation.xml',f'<p:presentation {P}><p:sldIdLst><p:sldId id="1" r:id="r1"/><p:sldId id="2" r:id="r2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>'),
 ('ppt/_rels/presentation.xml.rels',R%(rel('r1','slides/slide1.xml')+rel('r2','slides/slide2.xml'))),
 ('ppt/slides/slide1.xml',s1),('ppt/slides/slide2.xml',s2),
 ('ppt/slides/_rels/slide1.xml.rels',R%(rel('r1','../slideLayouts/l1.xml')+rel('r3','../media/a.png'))),
 ('ppt/slideLayouts/l1.xml',f'<p:sldLayout {P}><p:cSld><p:spTree>'+sp('<p:ph type="title"/>',xf(800000,400000,10000000,1200000),para('提示'))+sp('',xf(0,6600000,12192000,258000)+'<a:solidFill><a:srgbClr val="224466"/></a:solidFill>','')+'</p:spTree></p:cSld></p:sldLayout>'),
 ('ppt/slideLayouts/_rels/l1.xml.rels',R%rel('r1','../slideMasters/m1.xml')),
 ('ppt/slideMasters/m1.xml',f'<p:sldMaster {P}><p:cSld><p:spTree/></p:cSld></p:sldMaster>'),
 ('ppt/slideMasters/_rels/m1.xml.rels',R%rel('r1','../theme/t1.xml')),
 ('ppt/theme/t1.xml',f'<a:theme {P}><a:themeElements><a:clrScheme><a:dk1><a:sysClr val="windowText" lastClr="101010"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:lt2><a:srgbClr val="EEF4FA"/></a:lt2><a:accent1><a:srgbClr val="C04080"/></a:accent1></a:clrScheme></a:themeElements></a:theme>'),
 ('ppt/media/a.png',png)])
O='xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:t" xmlns:table="urn:tb" xmlns:draw="urn:d" xmlns:style="urn:s" xmlns:fo="urn:fo" xmlns:svg="urn:svg" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:presentation="urn:p"'
z('文.odt',[('content.xml',f'<office:document-content {O}><office:body><office:text><text:h text:outline-level="1">标题一</text:h><text:p>正文<text:span>里的</text:span></text:p><table:table><table:table-row><table:table-cell><text:p>甲</text:p></table:table-cell><table:table-cell><text:p>乙</text:p></table:table-cell></table:table-row></table:table><text:p><draw:frame><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p></office:text></office:body></office:document-content>'),('Pictures/a.png',png)])
z('表.ods',[('content.xml',f'<office:document-content {O}><office:body><office:spreadsheet><table:table table:name="表一"><table:table-row><table:table-cell table:number-columns-repeated="3"><text:p>重复</text:p></table:table-cell><table:table-cell><text:p>尾</text:p></table:table-cell><table:table-cell table:number-columns-repeated="1000"/></table:table-row><table:table-row/><table:table-row><table:table-cell/><table:table-cell><text:p>二</text:p></table:table-cell></table:table-row></table:table><table:table table:name="表二"/></office:spreadsheet></office:body></office:document-content>')])
z('片.odp',[('content.xml',f'<office:document-content {O}><office:automatic-styles><style:style style:name="dp1"><style:drawing-page-properties draw:fill-color="#203040"/></style:style><style:style style:name="T1"><style:text-properties fo:font-size="32pt" fo:color="#ffcc00" fo:font-weight="bold"/></style:style></office:automatic-styles><office:body><office:presentation><draw:page draw:style-name="dp1"><draw:frame svg:x="2cm" svg:y="1cm" svg:width="20cm" svg:height="3cm"><draw:text-box><text:p><text:span text:style-name="T1">开放格式的标题</text:span></text:p></draw:text-box></draw:frame><draw:frame svg:x="2cm" svg:y="6cm" svg:width="8cm" svg:height="5cm"><draw:image xlink:href="Pictures/a.png"/></draw:frame></draw:page></office:presentation></office:body></office:document-content>'),('Pictures/a.png',png)])
w('坏.pdf','%PDF-1.4 坏的'); w('坏.png',b'\x89PNG\r\n\x1a\n0000'); w('坏.docx',b'PK\x03\x04xx'); w('坏.mp4',b'\0\0\0\x18ftypisom\0\0\2\0isommp41' + b'\0\0\x10\0mdat' + b'\x55' * 4088)
w('不是.jpg','其实是文字'); w('程序.exe',b'MZ');
os.makedirs(d+'夹/子',exist_ok=True); w('夹/甲.txt','甲'); w('夹/乙10.txt','乙'); w('夹/乙2.txt','乙')

# 有目录、有各种排版的长文。
long='\n\n'.join(f"{'#' * (1 + n % 3)} 第 {n + 1} 节\n\n" + ('这一节讲的是**编出来的**内容，带 `代码`、*斜体*、~~删掉的~~和[链接](https://example.com)，长到要折行，看看折行以后的行距。' * 3) + '\n\n> 引用的一段\n> 第二行\n\n1. 第一\n2. 第二\n   - 里面的\n\n---' for n in range(12))
w('文章.md', '# 很长的文章\n\n' + long + '\n\n```python\ndef add(a, b):\n    # 注释\n    return a + b  # 1 + 2\n```\n\n| 名称 | 数量 | 备注 |\n|:--|--:|:-:|\n| 甲 | 12 | 短 |\n| 乙乙乙 | 3 | 这一格的字很多，要折行才放得下，看看别的格子怎么对齐 |\n')
w('代码.rs', '//! 说明\nuse std::fmt;\n\n/// 一个点。\n#[derive(Clone)]\npub struct Point {\n\tx: f32, // 横\n\ty: f32,\n}\n\nimpl fmt::Display for Point {\n\tfn fmt(&self, f: &mut fmt::Formatter<\'_>) -> fmt::Result {\n\t\twrite!(f, "({}, {})", self.x, self.y)\n\t}\n}\n' * 12)
w('大表.csv', '编号,名称,数量,说明\n' + ''.join(f'{n},第 {n} 行,{n * 7 % 100},"带逗号的,一段说明"\n' for n in range(1, 400)))
pages=[]
for n in range(12):
    page=Image.new('RGB', (595, 842) if n % 4 else (842, 595), 'white'); g=ImageDraw.Draw(page); g.rectangle((40, 40, page.width - 40, 120), fill=(40 + n * 15, 110, 200 - n * 10))
    for line in range(16): g.rectangle((40, 160 + line * 24, page.width - 60 - line * 37 % 200, 168 + line * 24), fill=(90, 90, 90))
    pages.append(page)
pages[0].save(d + '多页.pdf', save_all=True, append_images=pages[1:], resolution=72)
def text_pdf(path, count):
    """每页两行字的 PDF，中间空着，压缩了内容。"""
    import zlib
    objects={1: b'<< /Type /Catalog /Pages 2 0 R >>', 3: b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>'}
    for n in range(count):
        body=zlib.compress(b'BT /F 24 Tf 60 742 Td (Page %d has some words) Tj 0 -42 Td (and a second line) Tj ET' % (n + 1))
        objects[4 + 2 * n]=b'<< /Filter /FlateDecode /Length %d >>\nstream\n%s\nendstream' % (len(body), body)
        objects[5 + 2 * n]=b'<< /Type /Page /Parent 2 0 R /Contents %d 0 R >>' % (4 + 2 * n)
    objects[2]=b'<< /Type /Pages /Count %d /Kids [%s] /MediaBox [0 0 595 842] /Resources << /Font << /F 3 0 R >> >> >>' % (count, b' '.join(b'%d 0 R' % (5 + 2 * n) for n in range(count)))
    out=bytearray(b'%PDF-1.7\n'); rows=b'0000000000 65535 f \n'
    for n in sorted(objects): rows += b'%010d 00000 n \n' % len(out); out += b'%d 0 obj\n%s\nendobj\n' % (n, objects[n])
    start=len(out); out += b'xref\n0 %d\n%strailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n' % (len(objects) + 1, rows, len(objects) + 1, start)
    open(path, 'wb').write(out)

text_pdf(d + '带字.pdf', 60)
import math,struct,wave
with wave.open(d + '曲.wav', 'wb') as f:
    f.setnchannels(1); f.setsampwidth(2); f.setframerate(22050)
    f.writeframes(b''.join(struct.pack('<h', int(3000 * math.sin(n * 440 * math.tau / 22050))) for n in range(22050 * 6)))

def avi(path, frames, rate):
    """每帧一张 JPEG 的 AVI。"""
    chunk=lambda name, data: name + struct.pack('<I', len(data)) + data + b'\0' * (len(data) % 2)
    pack=lambda kind, data: chunk(b'LIST', kind + data)
    width, height=frames[0].size; coded=[]
    for frame in frames: b=io.BytesIO(); frame.save(b, 'JPEG', quality=80); coded.append(b.getvalue())
    most=max(map(len, coded))
    main=struct.pack('<14I', 1000000 // rate, most * rate, 0, 0x10, len(coded), 0, 1, most, width, height, 0, 0, 0, 0)
    stream=b'vidsMJPG' + struct.pack('<IHHIIIIIIII4H', 0, 0, 0, 0, 1, rate, 0, len(coded), most, 0xFFFFFFFF, 0, 0, 0, width, height)
    form=struct.pack('<IiiHH4sIiiII', 40, width, height, 1, 24, b'MJPG', width * height * 3, 0, 0, 0, 0)
    movie, index, at=b'', b'', 4
    for data in coded:
        index += b'00dc' + struct.pack('<III', 0x10, at, len(data)); piece=chunk(b'00dc', data); movie += piece; at += len(piece)
    body=pack(b'hdrl', chunk(b'avih', main) + pack(b'strl', chunk(b'strh', stream) + chunk(b'strf', form))) + pack(b'movi', movie) + chunk(b'idx1', index)
    open(path, 'wb').write(b'RIFF' + struct.pack('<I', len(body) + 4) + b'AVI ' + body)

shots=[]
for n in range(75):
    shot=Image.new('RGB', (640, 360), (20, 30, 60)); g=ImageDraw.Draw(shot); g.ellipse((n * 7, 120, n * 7 + 90, 210), fill=(240, 180, 40)); g.rectangle((0, 340, n * 640 // 75, 360), fill=(80, 200, 120)); shots.append(shot)
avi(d + '片子.avi', shots, 25)
media=os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'fixtures', 'media')
for n in ('h264-aac', 'h264-ipcm', 'h264-fpcm', 'hevc-ipcm'): shutil.copyfile(os.path.join(media, n + '.mp4'), d + n + '.mp4')
for n in range(1, 31): w(f'夹/子/第 {n} 个.txt', '内容' * n)
