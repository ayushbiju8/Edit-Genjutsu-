"""Bounded numeric crop-probe tests; no model or private footage needed."""
import importlib.util,json,pathlib,subprocess,tempfile,time,unittest
p=pathlib.Path(__file__).resolve().parents[1]/"scripts/local-clip-analysis.py"
spec=importlib.util.spec_from_file_location("crop_helper",p);m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
class CropTests(unittest.TestCase):
    def req(self):
        return {"version":1,"activity":"surfing","frames":[{"id":1,"time":0.3,"rect":[0,0,0.31640625,1]}]}
    def test_schema(self):
        r=self.req()
        self.assertEqual(m.parse_crop_request(json.dumps(r),1),r)
        for modify in (
            lambda r:r.update(activity="user arbitrary prompt"),
            lambda r:r.update(activity=[]),
            lambda r:r.update(extra=1),
            lambda r:r["frames"][0].update(id=True),
            lambda r:r["frames"][0].update(time=1.0),
            lambda r:r["frames"][0].update(rect=[0,0,0.05,1]),
            lambda r:r["frames"].append(dict(r["frames"][0])),
        ):
            bad=self.req();modify(bad)
            with self.assertRaises(ValueError):m.parse_crop_request(json.dumps(bad),1)
    def test_real_crop_timestamps_and_no_outside_pixels(self):
        with tempfile.TemporaryDirectory() as root:
            f=pathlib.Path(root)/"two-colours.mp4"
            subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=red:s=160x180:r=30:d=1","-f","lavfi","-i","color=blue:s=160x180:r=30:d=1","-filter_complex","hstack","-an","-c:v","mpeg4","-y",str(f)],check=True,timeout=10)
            deadline=time.monotonic()+12
            w,h,start=m.crop_geometry(f,1.,deadline)
            self.assertEqual((w,h),(320,180))
            a,t0=m.decode_exact_crop(f,.3,[0,0,.31640625,1],w,h,start,deadline)
            b,t1=m.decode_exact_crop(f,.3,[.68359375,0,1,1],w,h,start,deadline)
            self.assertAlmostEqual(t0,t1,places=6);self.assertLess(abs(t0-.3),.12)
            # Check centre pixel away from neutral fit padding.
            i=(112*224+112)*3
            self.assertGreater(a[i],a[i+2]+120);self.assertGreater(b[i+2],b[i]+120)
    def test_real_temporal_cut_and_common_origin(self):
        with tempfile.TemporaryDirectory() as root:
            f=pathlib.Path(root)/"temporal.mp4"
            subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=red:s=320x180:r=30:d=0.5","-f","lavfi","-i","color=blue:s=320x180:r=30:d=0.5","-filter_complex","concat=n=2:v=1:a=0","-an","-c:v","mpeg4","-y",str(f)],check=True,timeout=10)
            w,h,start=m.crop_geometry(f,1.,time.monotonic()+8)
            red,t0=m.decode_exact_crop(f,.3,[0,0,.31640625,1],w,h,start,time.monotonic()+8)
            blue,t1=m.decode_exact_crop(f,.7,[0,0,.31640625,1],w,h,start,time.monotonic()+8)
            self.assertLess(t0,.5);self.assertGreater(t1,.5)
            i=(112*224+112)*3
            self.assertGreater(red[i],red[i+2]+120);self.assertGreater(blue[i+2],blue[i]+120)
            shifted=pathlib.Path(root)/"shifted.mp4"
            subprocess.run(["ffmpeg","-v","error","-i",str(f),"-c","copy","-output_ts_offset","1","-y",str(shifted)],check=True,timeout=10)
            with self.assertRaises(ValueError):m.crop_geometry(shifted,1.,time.monotonic()+8)
    def test_non_square_pixels_preserve_display_aperture(self):
        with tempfile.TemporaryDirectory() as root:
            f=pathlib.Path(root)/"sar.mp4"
            subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=red:s=80x180:r=30:d=1","-f","lavfi","-i","color=blue:s=80x180:r=30:d=1","-filter_complex","hstack,setsar=2","-an","-c:v","mpeg4","-y",str(f)],check=True,timeout=10)
            w,h,start=m.crop_geometry(f,1.,time.monotonic()+8)
            self.assertEqual((w,h),(320,180))
            a,t=m.decode_exact_crop(f,.3,[0,0,.31640625,1],w,h,start,time.monotonic()+8)
            i=(112*224+112)*3
            self.assertGreater(a[i],a[i+2]+120)
if __name__=="__main__":unittest.main()
