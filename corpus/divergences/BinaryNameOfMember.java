class BinaryNameOfMember {
    Thread$State state = Thread.currentThread().getState(); // error: NJS0001
    public static void main(String[] args) {
        System.out.println(new BinaryNameOfMember().state);
    }
}
