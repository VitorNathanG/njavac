public class ArrayOfWildcardType {
    public static void main(String[] args) {
        System.out.println(String.class.getInterfaces()[0].getEnumConstants() == null); // error: NJS1001
    }
}
