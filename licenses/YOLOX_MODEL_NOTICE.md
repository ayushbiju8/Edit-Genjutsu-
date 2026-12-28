# Optional YOLOX-s model

The optional local detector is the OpenCV Zoo YOLOX-s FP32 ONNX artifact, not bundled or downloaded by the editor.

- Upstream: https://github.com/opencv/opencv_zoo/tree/main/models/object_detection_yolox
- Model owner: OpenCV / Open Source Vision Foundation; contributor attribution in the upstream README, Sri Siddarth Chakaravarthy. YOLOX research/training repository: https://github.com/Megvii-BaseDetection/YOLOX
- License: Apache-2.0 (the upstream model directory explicitly licenses all its files). Standard Apache-2.0 text is included in this repository as `NANODET_APACHE-2.0.txt`; the official YOLOX model license is also at https://huggingface.co/opencv/object_detection_yolox/blob/main/LICENSE
- Pinned revision: `78c368f74ce73ee28fc7a1be418a598c71b58b52`
- Artifact: `object_detection_yolox_2022nov.onnx`, 35,858,002 bytes, SHA-256 `c5c2d13e59ae883e6af3b45daea64af4833a4951c92d116ec270d9ddbe998063`.
- Local helper implements RGB preprocessing and grid decode for the pinned model from the upstream documented/demo algorithm, using NumPy and ONNX Runtime instead of OpenCV DNN.
