#[derive(Debug, Clone)]
pub enum CoreEvent {
    Gps(GpsLocation),

    Network(NetworkEvent),

    Input(InputEvent),
}

#[derive(Debug, Clone)]
pub enum NetworkEvent {
    Envelope(Envelope),
}

#[derive(Debug, Clone)]
pub enum InputEvent {
    AddFeature(Feature),

    RemoveFeature(String),

    SelectAt { map_pos: Point2 },

    OpenChat(String),

    CloseChat,
}
