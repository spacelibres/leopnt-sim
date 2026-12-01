import os, traceback
ROOT = os.path.dirname(os.path.abspath(__file__))
def note(message):
    with open(os.path.join(ROOT, "status.txt"), "a") as log:
        log.write(str(message) + "\n")
try:
    p = oDesktop.NewProject()
    p.InsertDesign("HFSS", "KuOpenWaveguide", "DrivenModal", "")
    d = p.SetActiveDesign("KuOpenWaveguide")
    editor = d.SetActiveEditor("3D Modeler")
    editor.SetModelUnits(["NAME:Units Parameter", "Units:=", "mm", "Rescale:=", False])
    def vacuum(name, origin, size):
        units = lambda x: str(x) + "mm"
        editor.CreateBox(["NAME:BoxParameters", "XPosition:=", units(origin[0]), "YPosition:=", units(origin[1]), "ZPosition:=", units(origin[2]),
                         "XSize:=", units(size[0]), "YSize:=", units(size[1]), "ZSize:=", units(size[2])],
                         ["NAME:Attributes", "Name:=", name, "MaterialValue:=", '"vacuum"', "SolveInside:=", True])
    vacuum("Air", [-35,-35,0], [70,70,35])
    vacuum("Guide", [-10,-5,-25], [20,10,25])
    editor.Unite(["NAME:Selections", "Selections:=", "Air,Guide"], ["NAME:UniteParameters", "KeepOriginals:=", False])
    centres = [(int(face), [float(s) for s in editor.GetFaceCenter(face)]) for face in editor.GetFaceIDs("Air")]
    note(centres)
    port = [min(centres, key=lambda x: x[1][2])[0]]
    maximum = max(pos[2] for _,pos in centres)
    radiation = [fid for fid,pos in centres if pos[2] > maximum * 0.25]
    walls = [fid for fid,_ in centres if fid not in port + radiation]
    assert len(port) == 1 and len(radiation) == 5 and len(walls) == 5
    b = d.GetModule("BoundarySetup")
    b.AssignPerfectE(["NAME:FlangeAndWalls", "Faces:=", walls])
    b.AssignRadiation(["NAME:OpenSpace", "Faces:=", radiation])
    b.AssignWavePort(["NAME:Feed", "Faces:=", port, "NumModes:=", 1,
                      "UseLineModeAlignment:=", False, "RenormalizeMode:=", False])
    note(list(b.GetExcitations()))
    a = d.GetModule("AnalysisSetup")
    a.InsertSetup("HfssDriven", ["NAME:Ku", "SolveType:=", "Single", "Frequency:=", "11.7GHz",
                  "MaximumPasses:=", 8, "MinimumPasses:=", 2, "MinimumConvergedPasses:=", 2,
                  "MaxDeltaS:=", 0.015, "BasisOrder:=", 1])
    a.InsertFrequencySweep("Ku", ["NAME:ReceiveBand", "IsEnabled:=", True, "RangeType:=", "LinearCount",
                  "RangeStart:=", "11.55GHz", "RangeEnd:=", "11.85GHz", "RangeCount:=", 3,
                  "Type:=", "Discrete", "SaveFields:=", True, "SaveRadFields:=", True])
    rad = d.GetModule("RadField")
    rad.InsertInfiniteSphereSetup(["NAME:Sky", "UseCustomRadiationSurface:=", False,
                  "CSDefinition:=", "Theta-Phi", "Polarization:=", "Linear", "ThetaStart:=", "0deg",
                  "ThetaStop:=", "90deg", "ThetaStep:=", "5deg", "PhiStart:=", "-180deg",
                  "PhiStop:=", "180deg", "PhiStep:=", "5deg", "UseLocalCS:=", False])
    p.SaveAs(os.path.join(ROOT, "KuOpenWaveguide.aedt"), True)
    note("model saved")
    d.AnalyzeAll()
    note("solver returned")
    p.Save()
    reports = d.GetModule("ReportSetup")
    reports.CreateReport("RealizedGain", "Far Fields", "Data Table", "Ku : ReceiveBand",
                 ["Context:=", "Sky"], ["Theta:=", ["All"], "Phi:=", ["All"], "Freq:=", ["All"]],
                 ["X Component:=", "Theta", "Y Component:=", ["dB(RealizedGainTotal)"]])
    reports.ExportToFile("RealizedGain", os.path.join(ROOT, "gain.csv"), False)
    note("far field exported")
    d.ExportConvergence("Ku", "", os.path.join(ROOT, "convergence.conv"))
    reports.CreateReport("FeedReflection", "Modal Solution Data", "Data Table", "Ku : ReceiveBand",
                 [], ["Freq:=", ["All"]],
                 ["X Component:=", "Freq", "Y Component:=", ["dB(S(Feed,Feed))"]])
    reports.ExportToFile("FeedReflection", os.path.join(ROOT, "s11.csv"), False)
    p.Save()
    note("feed and convergence exported")
except:
    note(traceback.format_exc())
    try:
        for message in oDesktop.GetMessages("", "", 0):
            note(message)
    except:
        pass
