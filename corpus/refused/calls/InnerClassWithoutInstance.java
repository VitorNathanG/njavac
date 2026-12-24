class InnerClassWithoutInstance {
    class Inner {
    }

    public static void main(String[] args) {
        new Inner(); // error: NJS0001
    }
}
