import io
import unittest

from metal_intervals import blit_counts, cycles, intervals


class MetalIntervals(unittest.TestCase):
    def test_xml_uses_recorded_pid_and_first_duration(self):
        source = io.StringIO("""<trace-query-result><node>
        <row><start-time id="1">12</start-time><duration id="2">18</duration>
          <duration id="3">450</duration>
          <formatted-label id="4" fmt="Command Buffer 1:Blit Command 0">
            <process id="5" fmt="wineloader (92)"/>
          </formatted-label>
          <gpu-state id="6" fmt="Active"/><process ref="5"/>
        </row>
        <row><start-time ref="1"/><duration ref="2"/><formatted-label ref="4"/>
          <gpu-state ref="6"/><process id="7" fmt="wineloader (192)"/>
        </row>
        <row><start-time ref="1"/><duration ref="2"/>
          <formatted-label id="8" fmt="Command Buffer 2:MetalFX_Temporal_BBR_PreProcessing"/>
          <gpu-state ref="6"/><process ref="5"/>
        </row>
        <row><start-time ref="1"/><duration ref="2"/><formatted-label ref="4"/>
          <gpu-state id="9" fmt="Idle"/><process ref="5"/>
        </row>
        </node></trace-query-result>""")
        self.assertEqual(list(intervals(source, 92)),
                         [(12, 30, "Blit", False), (12, 30, "MetalFX", True)])

    def test_overlap_crossing_boundaries_and_partial_frames(self):
        events = [(start, start + 2, "MetalFX", True) for start in (10, 20, 30)]
        events += [(5, 14, "Render", False), (12, 15, "Render", False),
                   (13, 23, "Compute", False), (20, 22, "Blit", False)]
        first, second = cycles(reversed(events))
        self.assertEqual(first["Total"], 10)
        self.assertEqual(first["GPU active"], 10)
        self.assertEqual(first["Render"], 5)
        self.assertEqual(first["Render alone"], 1)
        self.assertEqual(first["Compute alone"], 5)
        self.assertEqual(second["GPU active"], 3)
        self.assertEqual(second["Compute alone"], 1)
        self.assertEqual(second["Blit alone"], 0)
        self.assertEqual(second["No game GPU work"], 7)

    def test_missing_or_duplicate_anchor_does_not_invent_intervals(self):
        self.assertEqual(list(cycles([(0, 8, "Compute", False)])), [])
        self.assertEqual(list(cycles([(0, 8, "MetalFX", True)] * 2)), [])

    def test_blits_use_encoded_order_and_distinct_buffers(self):
        commands = {}
        xml = []
        for n, (buffer, index, kind, time) in enumerate([
            (1, 0, "Compute", 17), (1, 1, "Blit", 14), (1, 2, "Compute", 11),
            (1, 1, "Blit", 21), (2, 1, "Blit", 20), (2, 2, "Render", 21),
            (2, 3, "Blit", 22), (2, 4, "Compute", 23), (2, 5, "Blit", 30),
        ]):
            xml.append(f"""<row><start-time id="s{n}">{time}</start-time>
                <duration id="d{n}">1</duration><gpu-state id="g{n}" fmt="Active"/>
                <formatted-label id="l{n}" fmt="Buffer:{kind} Command {index}"/>
                <process id="p{n}" fmt="wineloader (42)"/>
                <metal-command-buffer-id id="b{n}">{buffer}</metal-command-buffer-id></row>""")
        source = io.StringIO("<node>" + "".join(xml) + "</node>")
        list(intervals(source, 42, commands))
        first, second = blit_counts(commands, [30, 10, 20, 20])
        self.assertEqual(first, {"Blit commands": 1, "Between passes": 1, "Between compute": 1})
        self.assertEqual(second, {"Blit commands": 2, "Between passes": 1})
