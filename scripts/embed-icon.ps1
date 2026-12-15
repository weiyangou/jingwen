param([string]$Exe)
$ErrorActionPreference='Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class IconWriter {
 [DllImport("kernel32", CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr BeginUpdateResource(string file,bool delete);
 [DllImport("kernel32", CharSet=CharSet.Unicode,SetLastError=true)] static extern bool UpdateResource(IntPtr h,IntPtr type,IntPtr id,ushort lang,byte[] data,int size);
 [DllImport("kernel32", CharSet=CharSet.Unicode,SetLastError=true)] static extern bool EndUpdateResource(IntPtr h,bool discard);
 static void Check(bool ok){if(!ok) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());}
 public static void Apply(string path,byte[] ico){
  int count=BitConverter.ToUInt16(ico,4); byte[] group=new byte[6+14*count];Array.Copy(ico,group,6);
  var h=BeginUpdateResource(path,false);Check(h!=IntPtr.Zero);
  try{for(int i=0;i<count;i++){
   int pos=6+i*16,dest=6+i*14;Array.Copy(ico,pos,group,dest,12); group[dest+12]=(byte)(i+1);
   byte[] png=new byte[BitConverter.ToInt32(ico,pos+8)];Array.Copy(ico,BitConverter.ToInt32(ico,pos+12),png,0,png.Length);
   Check(UpdateResource(h,(IntPtr)3,(IntPtr)(i+1),0,png,png.Length));
  }Check(UpdateResource(h,(IntPtr)14,(IntPtr)1,0,group,group.Length));}
  catch{EndUpdateResource(h,true);throw;} Check(EndUpdateResource(h,false));
 }
}
"@
[IconWriter]::Apply((Resolve-Path $Exe).Path,[IO.File]::ReadAllBytes("$PSScriptRoot/../assets/jingwen.ico"))
