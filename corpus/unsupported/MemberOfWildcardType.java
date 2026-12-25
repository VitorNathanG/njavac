public class MemberOfWildcardType {
    public static void main(String[] args) {
        System.out.println(String.class.getInterfaces()[0].cast("")); // error: NJS1001
    }
}
