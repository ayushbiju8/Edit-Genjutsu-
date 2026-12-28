import importlib.util
import pathlib
import tempfile
import unittest
p=pathlib.Path(__file__).resolve().parents[1]/'scripts/local-nanodet-analysis.py'
spec=importlib.util.spec_from_file_location('local_nanodet',p)
m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
class DetectorTests(unittest.TestCase):
    def test_classes_and_geometry(self):
        self.assertEqual(m.parse_classes('person,bicycle,car,motorcycle'),(0,1,2,3))
        for bad in ['person,person','person;touch x','unknown','']:
            with self.assertRaises(ValueError):m.parse_classes(bad)
        self.assertEqual(m.display_geometry({'width':1920,'height':1080,'sample_aspect_ratio':'1:1','side_data_list':[{'rotation':90}]}),(1080,1920))
        self.assertEqual(m.display_geometry({'width':720,'height':576,'sample_aspect_ratio':'16:15'}),(768,576))
        self.assertEqual(m.sized(1920,1080,832),(832,468))
    def test_letterbox_and_tile_mapping(self):
        b=m.map_box((104,156,208,260),(0,91,416,234),(0,0,832,468),(832,468))
        for a,c in zip(b,(.25,65/234,.5,169/234)):self.assertAlmostEqual(a,c)
        self.assertIsNone(m.map_box((0,0,100,80),(0,91,416,234),(0,0,832,468),(832,468)))
        b=m.map_box((0,0,416,416),(0,0,416,416),(416,26,416,416),(832,468))
        self.assertEqual(b,(.5,26/468,1.,442/468))
        self.assertEqual(len(m.tiles(832,468)),3)
    def test_nms_and_timestamps(self):
        b=(.1,.1,.3,.4)
        hits=m.nms([(0,.5,b),(0,.8,b),(1,.7,b)])
        self.assertEqual(hits,[(0,.8,b),(1,.7,b)])
        good=b' n:   0 pts: 0 pts_time:0 foo\n n: 1 pts: 500 pts_time:0.5 bar\n'
        self.assertEqual(m.parse_times(good,1.,2),[0.,.5])
        with self.assertRaises(ValueError):m.parse_times(good,1.,1)
        with self.assertRaises(ValueError):m.parse_times(good.replace(b'pts_time:0.5',b'pts_time:0'),1.,2)
        self.assertEqual(m.sample_count(300.,120),120)
        self.assertEqual(m.sample_count(.2,120),1)
    def test_ranges(self):
        self.assertEqual(m.parse_ranges('[[0,2],[4,5]]',10),[(0.,2.),(4.,5.)])
        for bad in ['[]','[[0,2],[1,3]]','[[0,true]]','[[0,11]]','[[0,0]]','[[0,NaN]]']:
            with self.assertRaises(ValueError):m.parse_ranges(bad,10)
    def test_foreground_exact_regions(self):
        import json
        r=[[1+i*.2,.4,.4,.5,.6] for i in range(5)]
        self.assertEqual(len(m.parse_foreground_regions(json.dumps(r),10)),5)
        for bad in [r[:4],r*4,[*r[:4],[1.8,.5,.4,.4,.6]],[*r[:4],[1.8,.4,.4,True,.6]],[*r[:4],[1.8,.4,.4,float("nan"),.6]],[r[0],r[0],*r[2:]]]:
            with self.assertRaises(ValueError):m.parse_foreground_regions(json.dumps(bad),10)
        log=b"[Parsed_showinfo_1 @ x] config in time_base: 1/1000, frame_rate: 30/1\n"
        for i,row in enumerate(r):
            log+=f"[Parsed_showinfo_1 @ x] n: {i} pts: {round(row[0]*1000)} pts_time:{row[0]}".encode()+b"\n"
        self.assertEqual(m.parse_exact_times(log,10,[row[0] for row in r]),[1,1.2,1.4,1.6,1.8])
        for bad_log in [log.replace(b"pts: 1200",b"pts: 1100"),log.replace(b"pts_time:1.2",b"pts_time:1.3"),log+b"[Parsed_showinfo_1 @ x] n: 6 pts: 2000 pts_time:2\n"]:
            with self.assertRaises(ValueError):m.parse_exact_times(bad_log,10,[row[0] for row in r])
    def test_file_guards(self):
        with tempfile.TemporaryDirectory() as td:
            f=pathlib.Path(td)/'bad.onnx';f.write_bytes(b'bad')
            with self.assertRaises(ValueError):m.verified_model(str(f))
            _,before=m.file_info(str(f),100,{'.onnx'});f.write_bytes(b'changed')
            with self.assertRaises(ValueError):m.check_unchanged(f,before)
            symlink=pathlib.Path(td)/'symlink.onnx';symlink.symlink_to(f)
            with self.assertRaises(ValueError):m.file_info(str(symlink),100,{'.onnx'})
if __name__=='__main__':unittest.main()
