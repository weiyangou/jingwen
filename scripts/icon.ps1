Add-Type -AssemblyName System.Drawing
function Draw-Icon($n){
 $b=[Drawing.Bitmap]::new($n,$n);$g=[Drawing.Graphics]::FromImage($b);$g.SmoothingMode='AntiAlias';$g.PixelOffsetMode='Half';$g.ScaleTransform(($n/128),($n/128))
 function brush($hex){[Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml("#$hex"))}
 function box($x,$y,$w,$h,$r,$color){$p=[Drawing.Drawing2D.GraphicsPath]::new();$d=2*$r; $p.AddArc($x,$y,$d,$d,180,90);$p.AddArc(($x+$w-$d),$y,$d,$d,270,90);$p.AddArc(($x+$w-$d),($y+$h-$d),$d,$d,0,90);$p.AddArc($x,($y+$h-$d),$d,$d,90,90);$p.CloseFigure();$g.FillPath($color,$p);$p.Dispose()}
 $green=brush '193D36';$white=brush 'FFFCF1';$orange=brush 'ED603D';$mint=brush '99CABC'
 box 4 4 120 120 29 ([Drawing.Drawing2D.LinearGradientBrush]::new([Drawing.Point]::new(0,0),[Drawing.Point]::new(100,128),[Drawing.Color]::FromArgb(47,95,83),[Drawing.Color]::FromArgb(17,42,38)))
 $p=[Drawing.Drawing2D.GraphicsPath]::new();$p.AddArc(31,20,20,20,180,90);$p.AddLine(73,20,97,44);$p.AddArc(77,88,20,20,0,90);$p.AddArc(31,88,20,20,90,90);$p.CloseFigure();$g.FillPath($white,$p)
 $p.Reset();$p.AddLine(73,20,97,44);$p.AddArc(73,28,16,16,90,90);$p.CloseFigure();$g.FillPath($mint,$p)
 box 43 43 23 7 3 $green; box 43 84 32 7 3 $green
 box 43 58 67 18 5 $orange
 $m=[IO.MemoryStream]::new();$b.Save($m,[Drawing.Imaging.ImageFormat]::Png);$g.Dispose();$b.Dispose();return ,$m.ToArray()
}
$sizes=16,20,24,32,40,48,64,96,128,256
$ms=[IO.MemoryStream]::new();$w=[IO.BinaryWriter]::new($ms);$w.Write([byte[]](0,0,1,0,$sizes.Count,0));$offset=6+16*$sizes.Count;$images=@()
foreach($n in $sizes){$data=Draw-Icon $n;$images+=,$data;$v=$n%256;$w.Write([byte[]]($v,$v,0,0,1,0,32,0));$w.Write([int]$data.Length);$w.Write([int]$offset);$offset+=$data.Length}
foreach($data in $images){$w.Write($data)}
[IO.File]::WriteAllBytes("$pwd/assets/jingwen.ico",$ms.ToArray());[IO.File]::WriteAllBytes("$pwd/assets/jingwen.png",(Draw-Icon 512));[IO.File]::WriteAllBytes("$pwd/.build/icon.png",$images[-1])
