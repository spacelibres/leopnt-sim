"""Solve the uniform section of the existing Ku waveguide as a two-port fixture."""
import os
import traceback

root = os.path.dirname(os.path.abspath(__file__))


def note(message):
    with open(os.path.join(root, "status.txt"), "a") as log:
        log.write(str(message) + "\n")


try:
    project = oDesktop.NewProject()
    project.InsertDesign("HFSS", "KuWaveguideThrough", "DrivenModal", "")
    design = project.SetActiveDesign("KuWaveguideThrough")
    editor = design.SetActiveEditor("3D Modeler")
    editor.SetModelUnits(["NAME:Units Parameter", "Units:=", "mm", "Rescale:=", False])
    editor.CreateBox(
        ["NAME:BoxParameters", "XPosition:=", "-10mm", "YPosition:=", "-5mm",
         "ZPosition:=", "-25mm", "XSize:=", "20mm", "YSize:=", "10mm", "ZSize:=", "25mm"],
        ["NAME:Attributes", "Name:=", "Guide", "MaterialValue:=", '"vacuum"', "SolveInside:=", True],
    )
    faces = [(int(face), tuple(float(x) for x in editor.GetFaceCenter(face)))
             for face in editor.GetFaceIDs("Guide")]
    feed = next(face for face, center in faces if center[2] == -25.0)
    exit_face = next(face for face, center in faces if center[2] == 0.0)
    walls = [face for face, center in faces if face not in (feed, exit_face)]
    assert len(walls) == 4
    boundaries = design.GetModule("BoundarySetup")
    boundaries.AssignPerfectE(["NAME:Walls", "Faces:=", walls])
    for name, face in (("Plane1", feed), ("Plane2", exit_face)):
        boundaries.AssignWavePort(["NAME:" + name, "Faces:=", [face], "NumModes:=", 1,
                                   "UseLineModeAlignment:=", False, "RenormalizeMode:=", False])
    analysis = design.GetModule("AnalysisSetup")
    analysis.InsertSetup("HfssDriven",
                         ["NAME:Ku", "SolveType:=", "Single", "Frequency:=", "11.7GHz",
                          "MaximumPasses:=", 10, "MinimumPasses:=", 2,
                          "MinimumConvergedPasses:=", 2, "MaxDeltaS:=", 0.005, "BasisOrder:=", 1])
    analysis.InsertFrequencySweep("Ku",
                                  ["NAME:ReceiveBand", "IsEnabled:=", True, "RangeType:=", "LinearCount",
                                   "RangeStart:=", "11.55GHz", "RangeEnd:=", "11.85GHz",
                                   "RangeCount:=", 61, "Type:=", "Discrete",
                                   "SaveFields:=", False, "SaveRadFields:=", False])
    project.SaveAs(os.path.join(root, "KuWaveguideThrough.aedt"), False)
    note("Solving HFSS two-port waveguide fixture")
    design.AnalyzeAll()
    reports = design.GetModule("ReportSetup")
    reports.CreateReport(
        "ComplexTransmission", "Modal Solution Data", "Data Table", "Ku : ReceiveBand",
        [], ["Freq:=", ["All"]],
        ["X Component:=", "Freq", "Y Component:=", ["re(S(Plane2,Plane1))", "im(S(Plane2,Plane1))"]],
    )
    reports.ExportToFile("ComplexTransmission", os.path.join(root, "s21.csv"), False)
    design.ExportConvergence("Ku", "", os.path.join(root, "convergence.conv"))
    note("Complex S21 and mesh convergence exported")
    project.Save()
except:
    note(traceback.format_exc())
    raise
