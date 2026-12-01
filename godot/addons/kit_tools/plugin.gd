@tool
extends EditorPlugin
## Project > Tools > "Bake Kit Lighting" on the open scene.
## Headless-ish automation: KIT_AUTOBAKE=res://path/scene.tscn godot -e --path .

const MENU := "Bake Kit Lighting"


func _enter_tree() -> void:
	add_tool_menu_item(MENU, _bake_current)
	var auto := OS.get_environment("KIT_AUTOBAKE")
	if auto != "":
		_autobake.call_deferred(auto)


func _exit_tree() -> void:
	remove_tool_menu_item(MENU)


func _autobake(path: String) -> void:
	await get_tree().create_timer(2.0).timeout
	EditorInterface.open_scene_from_path(path)
	await get_tree().create_timer(3.0).timeout
	await _bake_current()
	EditorInterface.save_scene()
	await get_tree().create_timer(1.0).timeout
	print("KIT AUTOBAKE FINISHED")
	get_tree().quit()


func _bake_current() -> void:
	var root := EditorInterface.get_edited_scene_root()
	if root == null:
		push_error("Kit Tools: no scene open")
		return
	var lightmaps := root.find_children("*", "LightmapGI", true, false)
	if lightmaps.is_empty():
		push_error("Kit Tools: add a LightmapGI node to the scene first")
		return
	var lm: LightmapGI = lightmaps[0]
	# Give the bake a target file up front, otherwise the editor asks with a file dialog.
	if lm.light_data == null and root.scene_file_path != "":
		var data_path := root.scene_file_path.get_basename() + ".lmbake"
		if not ResourceLoader.exists(data_path):
			ResourceSaver.save(LightmapGIData.new(), data_path)
		lm.light_data = load(data_path)

	var pieces := root.find_children("*", "KitPiece", true, false)
	for p in pieces:
		p.spawn_bake_lights()
	# Characters shouldn't end up baked into the level.
	var hidden: Array[Node3D] = []
	for n in root.find_children("*", "CharacterBody3D", true, false):
		if n.visible:
			n.visible = false
			hidden.append(n)
	print("Kit Tools: baking %d pieces" % pieces.size())

	EditorInterface.get_selection().clear()
	EditorInterface.get_selection().add_node(lm)
	EditorInterface.edit_node(lm)
	await get_tree().process_frame
	await get_tree().process_frame

	var button := _find_button(EditorInterface.get_base_control(), "Bake Lightmaps")
	if button == null:
		push_error("Kit Tools: couldn't find the Bake Lightmaps button; select the LightmapGI and bake by hand")
	else:
		button.pressed.emit()  # runs the bake (blocking, with a progress dialog)
		await get_tree().process_frame
		_report_dialogs(EditorInterface.get_base_control().get_tree().root)

	for p in pieces:
		p.clear_bake_lights()
	for n in hidden:
		n.visible = true
	print("Kit Tools: bake done")


func _find_button(node: Node, text: String) -> Button:
	if node is Button and (node as Button).text == text:
		return node
	for c in node.get_children():
		var found := _find_button(c, text)
		if found:
			return found
	return null


## Prints any editor dialog that popped up (errors, save prompts) so automated runs can see why.
func _report_dialogs(node: Node) -> void:
	if node is AcceptDialog and (node as AcceptDialog).visible:
		var d := node as AcceptDialog
		print("Kit Tools: dialog '%s': %s" % [d.title, d.dialog_text])
	for c in node.get_children():
		_report_dialogs(c)
