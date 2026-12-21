-- Après la restauration du mélangeur, ne pas réutiliser l'atténuation
-- d'une dictée précédente. Ne toucher ni au mute ni aux volumes des canaux.
SimpleEventHook {
  name = "node/codex-gain",
  after = "node/restore-stream",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-added" },
      Constraint { "media.class", "=", "Stream/Output/Audio" },
      Constraint { "application.name", "=", "Chromium" },
    },
  },
  execute = function (event)
    local node = event:get_subject ()
    local binary = node.properties["application.process.binary"]
    if binary == "ChatGPT" or binary == "ChatGPT (deleted)" then
      node:set_param ("Props", Pod.Object {
        "Spa:Pod:Object:Param:Props", "Props", volume = 1.0,
      })
    end
  end,
}:register ()
