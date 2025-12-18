fn main() {
    tonic_build::configure()
        .compile(&["../proto/bie.proto"], &["../proto"]).unwrap();
}