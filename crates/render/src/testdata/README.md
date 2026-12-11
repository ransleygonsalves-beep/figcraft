# Render test data

`counter-96x64-24fps.mp4`: one second of ffmpeg's synthetic `testsrc2` pattern (a moving
pattern and a frame counter), 96 × 64 at 24 frames a second, H.264 baseline without B-frames.
Made for these tests, no outside material in it:

    ffmpeg -f lavfi -i "testsrc2=size=96x64:rate=24:duration=1" -c:v libx264 -profile:v baseline \
      -bf 0 -pix_fmt yuv420p -movflags +faststart counter-96x64-24fps.mp4
